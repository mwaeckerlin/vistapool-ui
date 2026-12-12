//! The optional Modbus source: Modbus TCP to an RS485 gateway on the controller's bus, with the
//! register map of the NeoPool controller as `python-neopool-modbus` documents and uses it.
//! Measurements are input registers (function 0x04), everything else holding registers (0x03);
//! a write uses function 0x10, then saves to EEPROM (0x02F0) and applies (0x02F5).

use crate::control::ControlSource;
use crate::source::{BoxFuture, SourceError};
use readings::points::Point;
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// The firmware refuses a request for more than 31 registers.
pub const MAX_READ: u16 = 31;
/// The pause between two requests to the controller.
const GAP: Duration = Duration::from_millis(50);
/// The pause around saving and applying a write.
const APPLY_GAP: Duration = Duration::from_millis(100);

pub const EEPROM_SAVE: u16 = 0x02F0;
pub const EXEC: u16 = 0x02F5;
pub const RELAY_STATE: u16 = 0x010E;
pub const FILTRATION_MODE: u16 = 0x0411;
pub const MANUAL_FILTRATION: u16 = 0x0413;
pub const LIGHT_FUNCTION: u16 = 0x047B;
/// The function code that makes a relay the light.
pub const LIGHT_CODE: u16 = 2;
/// The relay mode of a timer block: always on, always off.
pub const ALWAYS_ON: u16 = 3;
pub const ALWAYS_OFF: u16 = 4;
/// The registers of a timer block; times are u32, low word first, in seconds since midnight.
pub const TIMER_LENGTH: u16 = 15;

/// The timer blocks of the filtration.
pub const FILTRATION_TIMERS: [u16; 3] = [0x0434, 0x0443, 0x0452];
pub const LIGHT_TIMER: u16 = 0x0470;
/// The timer block, the function register, the function code and the relay bit of AUX1 to AUX4.
pub const AUX: [(u16, u16, u16, u16); 4] = [(0x04AC, 0x04B7, 0x0800, 0x0008), (0x04BB, 0x04C6, 0x1000, 0x0010), (0x04CA, 0x04D5, 0x2000, 0x0020), (0x04D9, 0x04E4, 0x4000, 0x0040)];

/// The pages of the register map one round reads, as `python-neopool-modbus` reads them in a full
/// read: function code, first register, count.
pub const READS: [(u8, u16, u16); 11] = [
    // MEASURE: the measurements, the module states, the relays and the notification register
    (0x04, 0x0100, 18),
    // MODBUS
    (0x03, 0x0000, 16),
    // GLOBAL
    (0x03, 0x0206, 20),
    (0x03, 0x0280, 2),
    // FACTORY
    (0x03, 0x0300, 13),
    (0x03, 0x0322, 4),
    // INSTALLER, without the timer blocks
    (0x03, 0x0408, 31),
    (0x03, 0x0427, 13),
    (0x03, 0x04E8, 8),
    // USER: the setpoints
    (0x03, 0x0502, 14),
    // MISC
    (0x03, 0x0600, 16),
];
/// The timer blocks from 0x0434 to 0x04E7, 15 registers each: filtration 1 to 3, the light, AUX1
/// to AUX4 and the other timers of the map; a round reads them after the pages.
pub const FIRST_TIMER: u16 = 0x0434;
pub const TIMER_BLOCKS: u16 = 12;

/// A measurement: its key, its register, the divisor and the status register whose bit 15 says
/// whether the measuring module is detected (`None`: no such module flag).
const MEASUREMENTS: [(&str, u16, f64, Option<u16>); 6] = [
    ("temperature", 0x0106, 10.0, None),
    ("ph", 0x0102, 100.0, Some(0x0107)),
    ("orp", 0x0103, 1.0, Some(0x0108)),
    ("chlorine", 0x0104, 100.0, Some(0x0109)),
    ("conductivity", 0x0105, 1.0, Some(0x010A)),
    ("hydrolysis", 0x0101, 10.0, None),
];

/// A setpoint: its key, its holding register and the factor of the register value.
pub const SETPOINTS: [(&str, u16, f64); 5] = [
    ("ph_high", 0x0504, 100.0),
    ("ph_low", 0x0505, 100.0),
    ("orp_setpoint", 0x0508, 1.0),
    ("chlorine_setpoint", 0x050A, 100.0),
    ("hydrolysis_setpoint", 0x0502, 10.0),
];

const MODULE_DETECTED: u16 = 0x8000;

/// The registers one round read: input and holding, by address, and the first address of every
/// page the controller refused.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registers {
    pub input: BTreeMap<u16, u16>,
    pub holding: BTreeMap<u16, u16>,
    pub refused: Vec<u16>,
}

/// Whether a page holds a point of the control page: the measurements, the installer page with the
/// filtration mode and the manual pump, the setpoints and the timer blocks a write changes. A refusal of such a page fails the read; the
/// firmware of an older controller may refuse another page, which the round leaves out.
pub fn holds_points(function: u8, address: u16) -> bool {
    function == 0x04 || [0x0408, 0x0502, LIGHT_TIMER].contains(&address) || FILTRATION_TIMERS.contains(&address) || AUX.iter().any(|a| a.0 == address)
}

fn u32_at(registers: &BTreeMap<u16, u16>, address: u16) -> Option<u32> {
    Some(u32::from(*registers.get(&address)?) | (u32::from(*registers.get(&(address + 1))?) << 16))
}

/// The start and stop of a timer block in seconds since midnight; the stop is the start plus the interval.
pub fn timer(registers: &BTreeMap<u16, u16>, block: u16) -> Option<(u32, u32)> {
    let on = u32_at(registers, block + 1)? % 86400;
    let interval = u32_at(registers, block + 7)?;
    Some((on, (on + interval) % 86400))
}

/// The value of every point the registers give.
pub fn values(r: &Registers) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for (key, address, divisor, status) in MEASUREMENTS {
        let detected = status.is_none_or(|s| r.input.get(&s).is_some_and(|v| v & MODULE_DETECTED != 0));
        let value = r.input.get(&address).filter(|_| detected).map(|v| Value::from(f64::from(*v as i16) / divisor));
        out.insert(key.to_owned(), value.unwrap_or(Value::Null));
    }
    for (key, address, factor) in SETPOINTS {
        out.insert(key.to_owned(), r.holding.get(&address).map_or(Value::Null, |v| Value::from(f64::from(*v) / factor)));
    }
    out.insert("filtration_mode".into(), r.holding.get(&FILTRATION_MODE).map_or(Value::Null, |v| Value::from(*v)));
    out.insert("filtration_pump".into(), r.holding.get(&MANUAL_FILTRATION).map_or(Value::Null, |v| Value::Bool(*v != 0)));
    for (i, block) in FILTRATION_TIMERS.iter().enumerate() {
        let times = timer(&r.holding, *block);
        out.insert(format!("filtration_timer{}_start", i + 1), times.map_or(Value::Null, |t| Value::from(t.0)));
        out.insert(format!("filtration_timer{}_stop", i + 1), times.map_or(Value::Null, |t| Value::from(t.1)));
    }
    // the light is on where its relay is switched on for good; a light on its timer reads as off
    out.insert("light".into(), r.holding.get(&LIGHT_TIMER).map_or(Value::Null, |v| Value::Bool(*v == ALWAYS_ON)));
    for (i, (_, _, _, bit)) in AUX.iter().enumerate() {
        out.insert(format!("aux{}", i + 1), r.input.get(&RELAY_STATE).map_or(Value::Null, |v| Value::Bool(v & bit != 0)));
    }
    out.insert(REGISTERS.into(), registers_value(r));
    out
}

/// The key under which a read of the gateway carries every register it read.
pub const REGISTERS: &str = "registers";

/// Every register of a round, by table and by address as `0x0100`, as the system page lists them.
pub fn registers_value(r: &Registers) -> Value {
    let table = |t: &BTreeMap<u16, u16>| Value::Object(t.iter().map(|(a, v)| (format!("{a:#06x}"), Value::from(*v))).collect());
    let refused: Vec<String> = r.refused.iter().map(|a| format!("{a:#06x}")).collect();
    serde_json::json!({ "input": table(&r.input), "holding": table(&r.holding), "refused": refused })
}

/// One request of the Modbus TCP protocol: the header with transaction, protocol 0, length and
/// unit, then the function code and its data.
pub fn frame(transaction: u16, unit: u8, pdu: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(7 + pdu.len());
    out.extend_from_slice(&transaction.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&(pdu.len() as u16 + 1).to_be_bytes());
    out.push(unit);
    out.extend_from_slice(pdu);
    out
}

/// The meaning of a Modbus exception code.
fn exception(code: u8) -> String {
    let text = match code {
        1 => "illegal function",
        2 => "illegal data address",
        3 => "illegal data value",
        4 => "server device failure",
        6 => "server device busy",
        11 => "gateway target device failed to respond",
        _ => "exception",
    };
    format!("Modbus exception {code}: {text}")
}

pub struct ModbusSource {
    host: String,
    port: u16,
    unit: u8,
    timeout: std::sync::Mutex<Duration>,
    /// One conversation with the gateway at a time: a read round or a write.
    busy: tokio::sync::Mutex<()>,
}

struct Connection {
    stream: TcpStream,
    unit: u8,
    transaction: u16,
    timeout: Duration,
}

impl Connection {
    async fn call(&mut self, pdu: &[u8]) -> Result<Vec<u8>, SourceError> {
        self.transaction = self.transaction.wrapping_add(1);
        let timeout = self.timeout;
        let request = frame(self.transaction, self.unit, pdu);
        let work = async {
            self.stream.write_all(&request).await.map_err(|e| SourceError::Unreachable { detail: e.to_string() })?;
            let mut header = [0u8; 7];
            self.stream.read_exact(&mut header).await.map_err(|e| SourceError::Unreachable { detail: e.to_string() })?;
            let length = usize::from(u16::from_be_bytes([header[4], header[5]]));
            if u16::from_be_bytes([header[0], header[1]]) != self.transaction || length < 2 {
                return Err(SourceError::Unreadable { detail: format!("an answer with the header {header:02x?}") });
            }
            let mut body = vec![0u8; length - 1];
            self.stream.read_exact(&mut body).await.map_err(|e| SourceError::Unreachable { detail: e.to_string() })?;
            Ok(body)
        };
        let body = tokio::time::timeout(timeout, work).await.map_err(|_| SourceError::Timeout { seconds: timeout.as_secs_f64() })??;
        // the pause follows every answer, an exception included, as the round goes on after a refused page
        tokio::time::sleep(GAP).await;
        if body[0] == pdu[0] | 0x80 {
            return Err(SourceError::Rejected { detail: exception(body.get(1).copied().unwrap_or(0)) });
        }
        if body[0] != pdu[0] {
            return Err(SourceError::Unreadable { detail: format!("an answer to function {:#04x} for function {:#04x}", body[0], pdu[0]) });
        }
        Ok(body)
    }

    async fn read(&mut self, function: u8, address: u16, count: u16) -> Result<Vec<u16>, SourceError> {
        let mut pdu = vec![function];
        pdu.extend_from_slice(&address.to_be_bytes());
        pdu.extend_from_slice(&count.to_be_bytes());
        let body = self.call(&pdu).await?;
        let bytes = usize::from(*body.get(1).unwrap_or(&0));
        if bytes != usize::from(count) * 2 || body.len() < 2 + bytes {
            return Err(SourceError::Unreadable { detail: format!("{bytes} bytes for {count} registers at {address:#06x}") });
        }
        Ok(body[2..2 + bytes].chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect())
    }

    async fn write(&mut self, address: u16, values: &[u16]) -> Result<(), SourceError> {
        let mut pdu = vec![0x10];
        pdu.extend_from_slice(&address.to_be_bytes());
        pdu.extend_from_slice(&(values.len() as u16).to_be_bytes());
        pdu.push((values.len() * 2) as u8);
        for v in values {
            pdu.extend_from_slice(&v.to_be_bytes());
        }
        self.call(&pdu).await.map(|_| ())
    }

    /// Saves to EEPROM and applies, as the controller demands after a change of its settings.
    async fn save_and_apply(&mut self) -> Result<(), SourceError> {
        tokio::time::sleep(APPLY_GAP).await;
        self.write(EEPROM_SAVE, &[1]).await?;
        tokio::time::sleep(APPLY_GAP).await;
        self.apply().await
    }

    /// Applies without saving; the controller saves on its own every ten minutes.
    async fn apply(&mut self) -> Result<(), SourceError> {
        self.write(EXEC, &[1]).await?;
        tokio::time::sleep(APPLY_GAP).await;
        Ok(())
    }
}

impl ModbusSource {
    pub fn new(host: &str, port: u16, unit: u8, timeout: Duration) -> ModbusSource {
        ModbusSource { host: host.to_owned(), port, unit, timeout: std::sync::Mutex::new(timeout), busy: tokio::sync::Mutex::new(()) }
    }

    async fn connect(&self) -> Result<Connection, SourceError> {
        let timeout = *self.timeout.lock().expect("timeout lock");
        let stream = tokio::time::timeout(timeout, TcpStream::connect((self.host.as_str(), self.port)))
            .await
            .map_err(|_| SourceError::Timeout { seconds: timeout.as_secs_f64() })?
            .map_err(|e| SourceError::Unreachable { detail: e.to_string() })?;
        Ok(Connection { stream, unit: self.unit, transaction: 0, timeout })
    }

    async fn read_registers(&self) -> Result<Registers, SourceError> {
        let _one = self.busy.lock().await;
        let mut connection = self.connect().await?;
        let mut registers = Registers::default();
        let timers = (0..TIMER_BLOCKS).map(|i| (0x03, FIRST_TIMER + i * TIMER_LENGTH, TIMER_LENGTH));
        for (function, address, count) in READS.into_iter().chain(timers) {
            let values = match connection.read(function, address, count).await {
                Ok(values) => values,
                Err(SourceError::Rejected { detail }) if !holds_points(function, address) => {
                    tracing::warn!(page = %format!("{address:#06x}"), %detail, "the controller refuses a page of the register map; the round leaves it out");
                    registers.refused.push(address);
                    continue;
                }
                Err(error) => return Err(error),
            };
            let target = if function == 0x04 { &mut registers.input } else { &mut registers.holding };
            target.extend(values.into_iter().enumerate().map(|(i, v)| (address + i as u16, v)));
        }
        Ok(registers)
    }

    async fn write_point(&self, key: &str, value: &Value) -> Result<(), SourceError> {
        let _one = self.busy.lock().await;
        let mut c = self.connect().await?;
        if let Some((_, address, factor)) = SETPOINTS.iter().find(|(k, _, _)| *k == key) {
            let raw = (value.as_f64().unwrap_or_default() * factor).round();
            c.write(*address, &[raw as u16]).await?;
            return c.save_and_apply().await;
        }
        let on = value.as_bool().unwrap_or(false);
        match key {
            "filtration_mode" => {
                let mode = value.as_u64().unwrap_or_default() as u16;
                // leaving the manual mode switches the manual pump off first
                if c.read(0x03, FILTRATION_MODE, 1).await?.first() == Some(&0) && mode != 0 {
                    c.write(MANUAL_FILTRATION, &[0]).await?;
                }
                c.write(FILTRATION_MODE, &[mode]).await?;
                c.save_and_apply().await
            }
            "filtration_pump" => {
                c.write(MANUAL_FILTRATION, &[u16::from(on)]).await?;
                c.save_and_apply().await
            }
            "light" => {
                if on {
                    c.write(LIGHT_FUNCTION, &[LIGHT_CODE]).await?;
                }
                c.write(LIGHT_TIMER, &[if on { ALWAYS_ON } else { ALWAYS_OFF }]).await?;
                c.apply().await
            }
            _ if key.starts_with("aux") => {
                let index = key[3..].parse::<usize>().ok().filter(|n| (1..=4).contains(n)).ok_or_else(|| SourceError::Rejected { detail: format!("{key} is no relay") })?;
                let (block, function, code, _) = AUX[index - 1];
                if on {
                    c.write(function, &[code]).await?;
                }
                c.write(block, &[if on { ALWAYS_ON } else { ALWAYS_OFF }]).await?;
                c.apply().await
            }
            _ if key.starts_with("filtration_timer") => {
                let index = key[16..17].parse::<usize>().ok().filter(|n| (1..=3).contains(n)).ok_or_else(|| SourceError::Rejected { detail: format!("{key} is no timer") })?;
                let block = FILTRATION_TIMERS[index - 1];
                let mut registers = c.read(0x03, block, TIMER_LENGTH).await?;
                let map: BTreeMap<u16, u16> = registers.iter().enumerate().map(|(i, v)| (block + i as u16, *v)).collect();
                let (start, stop) = timer(&map, block).unwrap_or((0, 0));
                let seconds = value.as_u64().unwrap_or_default() as u32 % 86400;
                let (start, stop) = if key.ends_with("_start") { (seconds, stop) } else { (start, seconds) };
                let interval = (i64::from(stop) - i64::from(start)).rem_euclid(86400) as u32;
                for (offset, number) in [(1usize, start), (7, interval)] {
                    registers[offset] = (number & 0xFFFF) as u16;
                    registers[offset + 1] = (number >> 16) as u16;
                }
                c.write(block, &registers).await?;
                c.save_and_apply().await
            }
            _ => Err(SourceError::Rejected { detail: format!("{key} cannot be written over Modbus") }),
        }
    }
}

impl ControlSource for ModbusSource {
    fn id(&self) -> &'static str {
        "modbus"
    }

    fn address(&self) -> String {
        format!("{}:{} unit {}", self.host, self.port, self.unit)
    }

    fn writes(&self, point: &Point) -> bool {
        point.writable
    }

    fn read(&self) -> BoxFuture<'_, Result<BTreeMap<String, Value>, SourceError>> {
        Box::pin(async move { self.read_registers().await.map(|r| values(&r)) })
    }

    fn write<'a>(&'a self, key: &'a str, value: &'a Value) -> BoxFuture<'a, Result<(), SourceError>> {
        Box::pin(self.write_point(key, value))
    }

    fn set_timeout(&self, timeout: Duration) {
        *self.timeout.lock().expect("timeout lock") = timeout;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_request_carries_the_header_of_modbus_tcp() {
        assert_eq!(frame(1, 1, &[0x04, 0x01, 0x00, 0x00, 0x12]), vec![0, 1, 0, 0, 0, 6, 1, 0x04, 0x01, 0x00, 0x00, 0x12]);
        assert_eq!(exception(2), "Modbus exception 2: illegal data address");
    }

    #[test]
    fn the_registers_give_the_values_with_their_scaling() {
        let mut r = Registers::default();
        r.input.extend([(0x0101, 125), (0x0102, 720), (0x0103, 752), (0x0104, 120), (0x0105, 45), (0x0106, 282), (0x0107, 0x8000), (0x0108, 0x8000), (0x0109, 0), (0x010A, 0x8000), (0x010E, 0x0018)]);
        r.holding.extend([(0x0504, 750), (0x0505, 700), (0x0508, 750), (0x050A, 150), (0x0502, 80), (0x0411, 1), (0x0413, 0), (LIGHT_TIMER, 3)]);
        // timer 1 from 08:30 for 8 hours; timer 2 from 22:00 (79200 = 13664 + 1 × 65536) for 4 hours, past midnight
        r.holding.extend([(0x0435, 30600), (0x0436, 0), (0x043B, 28800), (0x043C, 0), (0x0444, 13664), (0x0445, 1), (0x044A, 14400), (0x044B, 0)]);
        let v = values(&r);
        assert_eq!(v["temperature"], json!(28.2));
        assert_eq!(v["ph"], json!(7.2));
        assert_eq!(v["orp"], json!(752.0));
        assert_eq!(v["chlorine"], Value::Null, "the chlorine module is not detected");
        assert_eq!(v["conductivity"], json!(45.0));
        assert_eq!(v["hydrolysis"], json!(12.5));
        assert_eq!((v["ph_high"].clone(), v["ph_low"].clone(), v["orp_setpoint"].clone(), v["chlorine_setpoint"].clone(), v["hydrolysis_setpoint"].clone()), (json!(7.5), json!(7.0), json!(750.0), json!(1.5), json!(8.0)));
        assert_eq!((v["filtration_mode"].clone(), v["filtration_pump"].clone()), (json!(1), json!(false)));
        assert_eq!((v["filtration_timer1_start"].clone(), v["filtration_timer1_stop"].clone()), (json!(30600), json!(59400)));
        assert_eq!((v["filtration_timer2_start"].clone(), v["filtration_timer2_stop"].clone()), (json!(79200), json!(7200)));
        assert_eq!(v["filtration_timer3_start"], Value::Null);
        assert_eq!((v["light"].clone(), v["aux1"].clone(), v["aux2"].clone(), v["aux3"].clone()), (json!(true), json!(true), json!(true), json!(false)));
    }

    #[test]
    fn every_read_stays_within_the_limit_of_the_firmware() {
        assert!(READS.iter().all(|(_, _, count)| *count <= MAX_READ));
    }

    #[test]
    fn the_timer_blocks_of_the_round_hold_the_written_timers() {
        let blocks: Vec<u16> = (0..TIMER_BLOCKS).map(|i| FIRST_TIMER + i * TIMER_LENGTH).collect();
        assert_eq!(blocks.last().map(|b| b + TIMER_LENGTH - 1), Some(0x04E7));
        for block in FILTRATION_TIMERS.iter().chain([LIGHT_TIMER].iter()).chain(AUX.iter().map(|a| &a.0)) {
            assert!(blocks.contains(block), "{block:#06x}");
        }
    }

    #[test]
    fn a_read_carries_every_register_by_its_address() {
        let r = Registers { input: BTreeMap::from([(0x0100, 7)]), holding: BTreeMap::from([(0x0600, 1)]), refused: vec![0x0300] };
        assert_eq!(values(&r)[REGISTERS], json!({ "input": { "0x0100": 7 }, "holding": { "0x0600": 1 }, "refused": ["0x0300"] }));
    }

    #[test]
    fn only_a_page_without_points_may_be_refused() {
        for (function, address, _) in READS {
            let expected = [(0x04, 0x0100), (0x03, 0x0408), (0x03, 0x0502)].contains(&(function, address));
            assert_eq!(holds_points(function, address), expected, "{address:#06x}");
        }
        assert!(holds_points(0x03, FILTRATION_TIMERS[1]) && holds_points(0x03, LIGHT_TIMER) && holds_points(0x03, AUX[3].0));
        assert!(!holds_points(0x03, 0x0461), "a timer block no write changes");
    }
}
