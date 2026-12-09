//! Optional USB HID transport. Opening a device is an explicit caller action.

use ledger_transport::APDUCommand;
use ledger_transport_hid::{TransportNativeHID, hidapi::HidApi};

use crate::{Apdu, ApduResponse, Transport};

pub struct HidTransport {
    device: TransportNativeHID,
}

impl HidTransport {
    pub fn open_first() -> Result<Self, String> {
        let api = HidApi::new().map_err(|error| error.to_string())?;
        let device = TransportNativeHID::new(&api).map_err(|error| error.to_string())?;
        Ok(Self { device })
    }

    pub fn available_devices() -> Result<usize, String> {
        let api = HidApi::new().map_err(|error| error.to_string())?;
        Ok(TransportNativeHID::list_ledgers(&api).count())
    }
}

impl Transport for HidTransport {
    fn exchange(&mut self, apdu: Apdu) -> Result<ApduResponse, String> {
        let answer = self
            .device
            .exchange(&APDUCommand {
                cla: apdu.cla,
                ins: apdu.ins,
                p1: apdu.p1,
                p2: apdu.p2,
                data: apdu.data,
            })
            .map_err(|error| error.to_string())?;
        Ok(ApduResponse {
            status: answer.retcode(),
            data: answer.data().to_vec(),
        })
    }
}
