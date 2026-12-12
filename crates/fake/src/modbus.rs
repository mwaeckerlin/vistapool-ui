//! A Modbus TCP gateway with a NeoPool controller behind it, for the tests: the documented register
//! pages with plausible values, functions 0x03, 0x04, 0x06 and 0x10, exceptions for unknown
//! addresses, a log of every write, and the relays the apply register (0x02F5) switches.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const EXEC: u16 = 0x02F5;
const RELAY_STATE: u16 = 0x010E;
/// The timer block and the relay bit of AUX1 to AUX4.
const AUX: [(u16, u16); 4] = [(0x04AC, 0x0008), (0x04BB, 0x0010), (0x04CA, 0x0020), (0x04D9, 0x0040)];

/// How the gateway answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModbusMode {
    Normal,
    /// Every request gets exception 4, server device failure.
    Exception,
    /// The gateway takes every request and never answers.
    Silent,
}

#[derive(Clone, Debug, Serialize)]
pub struct ModbusWrite {
    pub unit: u8,
    pub address: u16,
    pub values: Vec<u16>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ModbusState {
    pub input: BTreeMap<u16, u16>,
    pub holding: BTreeMap<u16, u16>,
    pub writes: Vec<ModbusWrite>,
    pub mode: ModbusMode,
}

/// The registers of the controller: every address of the pages of the register map
/// (`python-neopool-modbus`), with the values of a pool with pH, redox and conductivity modules,
/// no chlorine module, filtration timer 1 from 08:30 to 16:30, the light off and AUX1 on.
pub fn initial() -> ModbusState {
    let mut input: BTreeMap<u16, u16> = (0x0100..=0x0111).map(|a| (a, 0)).collect();
    input.extend([(0x0101, 125), (0x0102, 720), (0x0103, 752), (0x0104, 0), (0x0105, 45), (0x0106, 282), (0x0107, 0xC000), (0x0108, 0xC000), (0x0109, 0), (0x010A, 0x8000), (RELAY_STATE, 0x0008)]);
    let pages = [(0x0000u16, 0x000Fu16), (0x0206, 0x0219), (0x0280, 0x0281), (0x0300, 0x030C), (0x0322, 0x0325), (0x0408, 0x04EF), (0x0502, 0x050F), (0x0600, 0x060F)];
    let mut holding: BTreeMap<u16, u16> = pages
        .into_iter()
        .flat_map(|(from, to)| (from..=to).map(|a| (a, 0)))
        .collect();
    holding.extend([(0x02F0, 0), (EXEC, 0), (0x0411, 1), (0x0413, 0), (0x0502, 80), (0x0504, 750), (0x0505, 700), (0x0508, 750), (0x050A, 150)]);
    holding.extend([(0x0434, 1), (0x0435, 30600), (0x043B, 28800), (0x0470, 4)]);
    for (i, (block, _)) in AUX.iter().enumerate() {
        holding.insert(*block, if i == 0 { 3 } else { 4 });
    }
    ModbusState { input, holding, writes: Vec::new(), mode: ModbusMode::Normal }
}

pub struct ModbusFake {
    pub state: Mutex<ModbusState>,
    pub unit: u8,
}

fn exception(function: u8, code: u8) -> Vec<u8> {
    vec![function | 0x80, code]
}

impl ModbusFake {
    pub fn new(unit: u8) -> ModbusFake {
        ModbusFake { state: Mutex::new(initial()), unit }
    }

    /// The answer to one request: the function code and its data, or an exception.
    pub fn answer(&self, unit: u8, pdu: &[u8]) -> Option<Vec<u8>> {
        let mut state = self.state.lock().expect("modbus lock");
        let function = *pdu.first()?;
        match state.mode {
            ModbusMode::Silent => return None,
            ModbusMode::Exception => return Some(exception(function, 4)),
            ModbusMode::Normal => {}
        }
        // a gateway answers for a unit that is not on its bus with exception 11
        if unit != self.unit {
            return Some(exception(function, 11));
        }
        let word = |i: usize| pdu.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
        let (Some(address), Some(second)) = (word(1), word(3)) else { return Some(exception(function, 3)) };
        match function {
            0x03 | 0x04 => {
                // the firmware refuses a request for more than 31 registers
                if !(1..=31).contains(&second) {
                    return Some(exception(function, 3));
                }
                let table = if function == 0x04 { &state.input } else { &state.holding };
                let values: Option<Vec<u16>> = (0..second).map(|i| table.get(&(address + i)).copied()).collect();
                match values {
                    Some(values) => {
                        let mut out = vec![function, (values.len() * 2) as u8];
                        out.extend(values.iter().flat_map(|v| v.to_be_bytes()));
                        Some(out)
                    }
                    None => Some(exception(function, 2)),
                }
            }
            0x06 | 0x10 => {
                let values: Vec<u16> = if function == 0x06 { vec![second] } else { (0..usize::from(second)).filter_map(|i| word(6 + 2 * i)).collect() };
                if (0..values.len()).any(|i| !state.holding.contains_key(&(address + i as u16))) {
                    return Some(exception(function, 2));
                }
                for (i, v) in values.iter().enumerate() {
                    state.holding.insert(address + i as u16, *v);
                }
                state.writes.push(ModbusWrite { unit, address, values: values.clone() });
                if address == EXEC {
                    // the controller applies the relay modes: always on (3) and always off (4)
                    for (block, bit) in AUX {
                        let relays = state.input.get(&RELAY_STATE).copied().unwrap_or(0);
                        match state.holding.get(&block) {
                            Some(3) => state.input.insert(RELAY_STATE, relays | bit),
                            Some(4) => state.input.insert(RELAY_STATE, relays & !bit),
                            _ => None,
                        };
                    }
                }
                // both answers repeat the function, the address and the second word of the request
                Some(pdu[..5].to_vec())
            }
            _ => Some(exception(function, 1)),
        }
    }
}

async fn serve_connection(fake: Arc<ModbusFake>, mut stream: TcpStream) {
    loop {
        let mut header = [0u8; 7];
        if stream.read_exact(&mut header).await.is_err() {
            return;
        }
        let length = usize::from(u16::from_be_bytes([header[4], header[5]]));
        if length < 2 {
            return;
        }
        let mut pdu = vec![0u8; length - 1];
        if stream.read_exact(&mut pdu).await.is_err() {
            return;
        }
        let Some(answer) = fake.answer(header[6], &pdu) else {
            // silent: the connection stays open without an answer
            std::future::pending::<()>().await;
            return;
        };
        let mut out = header[..4].to_vec();
        out.extend_from_slice(&(answer.len() as u16 + 1).to_be_bytes());
        out.push(header[6]);
        out.extend_from_slice(&answer);
        if stream.write_all(&out).await.is_err() {
            return;
        }
    }
}

/// Serves Modbus TCP on the listener, one task per connection.
pub async fn serve(fake: Arc<ModbusFake>, listener: TcpListener) {
    while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(serve_connection(fake.clone(), stream));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_writes_exceptions_and_the_relays() {
        let fake = ModbusFake::new(1);
        assert_eq!(fake.answer(1, &[0x04, 0x01, 0x02, 0x00, 0x01]), Some(vec![0x04, 2, 0x02, 0xD0]), "pH 7.20");
        assert_eq!(fake.answer(1, &[0x03, 0x09, 0x00, 0x00, 0x01]), Some(vec![0x83, 2]), "an unknown address");
        assert_eq!(fake.answer(2, &[0x03, 0x05, 0x04, 0x00, 0x01]), Some(vec![0x83, 11]), "another unit");
        assert_eq!(fake.answer(1, &[0x03, 0x05, 0x00, 0x00, 32]), Some(vec![0x83, 3]), "more than 31 registers");
        assert_eq!(fake.answer(1, &[0x10, 0x05, 0x04, 0x00, 0x01, 2, 0x02, 0xE4]), Some(vec![0x10, 0x05, 0x04, 0x00, 0x01]));
        assert_eq!(fake.state.lock().unwrap().holding[&0x0504], 740);
        fake.answer(1, &[0x10, 0x04, 0xBB, 0x00, 0x01, 2, 0x00, 0x03]);
        assert_eq!(fake.state.lock().unwrap().input[&RELAY_STATE], 0x0008, "a relay mode applies with the apply register");
        fake.answer(1, &[0x10, 0x02, 0xF5, 0x00, 0x01, 2, 0x00, 0x01]);
        assert_eq!(fake.state.lock().unwrap().input[&RELAY_STATE], 0x0018);
        assert_eq!(fake.state.lock().unwrap().writes.len(), 3);
    }
}
