//! Bodies of invented answers, for the tests of this crate and of the one above it, which uses them
//! through the feature `testing`.

use crate::read::{Opened, Reader, open};
use crate::soap::{DEVICE, EVENTS, MEDIA1, MEDIA2, SOAP_12, TT, WSNT};

pub fn envelope(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><E:Envelope xmlns:E=\"{SOAP_12}\" xmlns:d=\"{DEVICE}\" \
         xmlns:m=\"{MEDIA2}\" xmlns:o=\"{MEDIA1}\" xmlns:e=\"{EVENTS}\" xmlns:n=\"{WSNT}\" \
         xmlns:t=\"{TT}\"><E:Body>{body}</E:Body></E:Envelope>"
    )
}

pub fn fault_body(subcode: &str, reason: &str) -> String {
    envelope(&format!(
        "<E:Fault xmlns:ter=\"http://www.onvif.org/ver10/error\"><E:Code><E:Value>E:Sender\
         </E:Value><E:Subcode><E:Value>ter:Odd</E:Value><E:Subcode><E:Value>{subcode}</E:Value>\
         </E:Subcode></E:Subcode></E:Code><E:Reason><E:Text xml:lang=\"en\">{reason}</E:Text>\
         </E:Reason></E:Fault>"
    ))
}

pub fn parsed<T>(namespace: &str, name: &str, body: &str, read: Reader<T>) -> T {
    match open(envelope(body).as_bytes(), namespace, name, read) {
        Ok(Opened::Answer(answer)) => answer,
        Ok(Opened::Fault(fault)) => panic!("{fault:?}"),
        Err(problem) => panic!("{problem}"),
    }
}
