//! Implementations & convenience functions for IPMI.
//!
//! This crate provides unix-file and RMCP protocols, and some convenience functions
//! for interacting with IPMI.

pub use ipmi_rs_core::*;

#[cfg(feature = "unix-file")]
mod file;

#[cfg(feature = "unix-file")]
pub use file::File;

#[cfg(feature = "rmcp")]
pub mod rmcp;

mod error;
pub use error::IpmiError;

use ipmi_rs_core::{
    connection::{CompletionErrorCode, IpmiCommand, Request},
    storage::sdr::{self, Record as SdrRecord},
};

pub struct Ipmi<CON> {
    inner: CON,
}

impl<CON> Ipmi<CON> {
    pub fn release(self) -> CON {
        self.inner
    }
}

impl<CON> From<CON> for Ipmi<CON>
where
    CON: connection::IpmiConnection,
{
    fn from(value: CON) -> Self {
        Self::new(value)
    }
}

impl<CON> Ipmi<CON>
where
    CON: connection::IpmiConnection,
{
    pub fn inner_mut(&mut self) -> &mut CON {
        &mut self.inner
    }

    pub fn new(inner: CON) -> Self {
        Self { inner }
    }

    pub fn sdrs(&mut self) -> SdrIter<'_, CON> {
        SdrIter {
            ipmi: self,
            cursor: SdrCursor::new(),
        }
    }

    pub fn send_recv<CMD>(
        &mut self,
        request: CMD,
    ) -> Result<CMD::Output, IpmiError<CON::Error, CMD::Error>>
    where
        CMD: IpmiCommand,
    {
        let target_address = request.target();

        let message = request.into();
        let (message_netfn, message_cmd) = (message.netfn(), message.cmd());
        let mut request = Request::new(message, target_address);

        let response = self.inner.send_recv(&mut request)?;

        if response.netfn() != message_netfn || response.cmd() != message_cmd {
            return Err(IpmiError::UnexpectedResponse {
                netfn_sent: message_netfn,
                netfn_recvd: response.netfn(),
                cmd_sent: message_cmd,
                cmd_recvd: response.cmd(),
            });
        }

        let map_error = |completion_code, error| IpmiError::Command {
            error,
            netfn: response.netfn(),
            cmd: response.cmd(),
            completion_code,
            data: response.data().to_vec(),
        };

        if let Ok(completion_code) = CompletionErrorCode::try_from(response.cc()) {
            let error = CMD::handle_completion_code(completion_code, response.data())
                .map(|e| IpmiError::Command {
                    error: e,
                    netfn: response.netfn(),
                    cmd: response.cmd(),
                    completion_code: Some(completion_code),
                    data: response.data().to_vec(),
                })
                .unwrap_or_else(|| IpmiError::Failed {
                    netfn: response.netfn(),
                    cmd: response.cmd(),
                    completion_code,
                    data: response.data().to_vec(),
                });

            return Err(error);
        }

        CMD::parse_success_response(response.data()).map_err(|err| map_error(None, err))
    }
}

/// A failed SDR read, including the record identity and original command error.
#[derive(Debug)]
pub enum SdrError<E> {
    Command {
        record_id: sdr::RecordId,
        error: IpmiError<E, (sdr::RecordParseError, Option<sdr::RecordId>)>,
    },
    Cycle(sdr::RecordId),
    UnexpectedRecordId {
        requested: sdr::RecordId,
        received: sdr::RecordId,
    },
}

/// Fallible, cycle-safe SDR traversal. This cursor owns no transport borrow,
/// allowing callers to read sensor values or adjust deadlines between records.
#[derive(Debug)]
pub struct SdrCursor {
    next_id: Option<sdr::RecordId>,
    visited: std::collections::HashSet<u16>,
}

impl Default for SdrCursor {
    fn default() -> Self {
        Self::new()
    }
}

impl SdrCursor {
    pub fn new() -> Self {
        Self {
            next_id: Some(sdr::RecordId::FIRST),
            visited: std::collections::HashSet::new(),
        }
    }

    /// Fetch one record or report one error. Recoverable parse failures advance
    /// to the next ID; transport failures and cycles end the traversal.
    pub fn next<CON: connection::IpmiConnection>(
        &mut self,
        ipmi: &mut Ipmi<CON>,
    ) -> Option<Result<SdrRecord, SdrError<CON::Error>>> {
        let current = self.next_id.take()?;
        if current.is_last() {
            return None;
        }
        if !self.visited.insert(current.value()) {
            return Some(Err(SdrError::Cycle(current)));
        }

        let result = match ipmi.send_recv(sdr::GetDeviceSdr::new(None, current)) {
            Ok(response) => {
                let received = response.record.header.id;
                // FIRST (0) selects the first record regardless of its actual ID.
                // All subsequent requests must return the requested record.
                if received.is_last() || (!current.is_first() && received != current) {
                    return Some(Err(SdrError::UnexpectedRecordId {
                        requested: current,
                        received,
                    }));
                }
                if received != current && !self.visited.insert(received.value()) {
                    return Some(Err(SdrError::Cycle(received)));
                }
                self.next_id = Some(response.next_entry);
                Ok(response.record)
            }
            Err(error) => {
                if let IpmiError::Command {
                    error: (_, Some(next)),
                    completion_code: None,
                    ..
                } = &error
                {
                    self.next_id = Some(*next);
                }
                Err(SdrError::Command {
                    record_id: current,
                    error,
                })
            }
        };
        Some(result)
    }
}

pub struct SdrIter<'ipmi, CON> {
    ipmi: &'ipmi mut Ipmi<CON>,
    cursor: SdrCursor,
}

impl<CON: connection::IpmiConnection> Iterator for SdrIter<'_, CON> {
    type Item = Result<SdrRecord, SdrError<CON::Error>>;

    fn next(&mut self) -> Option<Self::Item> {
        self.cursor.next(self.ipmi)
    }
}

#[cfg(test)]
mod sdr_tests {
    use super::*;
    use crate::connection::{IpmiConnection, Message, NetFn, Response};
    use std::collections::VecDeque;

    struct Mock {
        replies: VecDeque<(u16, Result<Response, &'static str>)>,
    }

    impl IpmiConnection for Mock {
        type SendError = &'static str;
        type RecvError = &'static str;
        type Error = &'static str;

        fn send(&mut self, _: &mut Request) -> Result<(), Self::SendError> {
            Err("unexpected send")
        }

        fn recv(&mut self) -> Result<Response, Self::RecvError> {
            Err("unexpected recv")
        }

        fn send_recv(&mut self, request: &mut Request) -> Result<Response, Self::Error> {
            let (id, reply) = self.replies.pop_front().expect("unexpected command");
            assert_eq!(request.cmd(), 0x23);
            assert_eq!(&request.data()[2..4], &id.to_le_bytes());
            reply
        }
    }

    fn reply(id: u16, next: u16, malformed: bool) -> Response {
        let mut bytes = vec![0]; // successful completion code
        bytes.extend(next.to_le_bytes());
        bytes.extend(id.to_le_bytes());
        // Unknown SDR record type: an empty payload is valid.
        bytes.extend([0x51, 0xc0, u8::from(malformed)]);
        Response::new(Message::new_response(NetFn::Storage, 0x23, bytes), 0).unwrap()
    }

    #[test]
    fn first_alias_and_cycle_are_handled_without_repeat_io() {
        let mut ipmi = Ipmi::new(Mock {
            replies: VecDeque::from([(0, Ok(reply(5, 6, false))), (6, Ok(reply(6, 5, false)))]),
        });
        let mut records = ipmi.sdrs();
        assert_eq!(records.next().unwrap().unwrap().header.id.value(), 5);
        assert_eq!(records.next().unwrap().unwrap().header.id.value(), 6);
        assert!(matches!(records.next(), Some(Err(SdrError::Cycle(id))) if id.value() == 5));
        assert!(records.next().is_none());
    }

    #[test]
    fn recoverable_parse_error_advances_and_transport_error_stops() {
        let mut ipmi = Ipmi::new(Mock {
            replies: VecDeque::from([
                (0, Ok(reply(1, 2, true))),
                (2, Ok(reply(2, 3, false))),
                (3, Err("transport")),
            ]),
        });
        let mut cursor = SdrCursor::new();
        assert!(matches!(
            cursor.next(&mut ipmi),
            Some(Err(SdrError::Command { .. }))
        ));
        assert_eq!(
            cursor.next(&mut ipmi).unwrap().unwrap().header.id.value(),
            2
        );
        assert!(matches!(
            cursor.next(&mut ipmi),
            Some(Err(SdrError::Command {
                error: IpmiError::Connection("transport"),
                ..
            }))
        ));
        assert!(cursor.next(&mut ipmi).is_none());
    }

    #[test]
    fn mismatched_record_terminates_and_last_sentinel_is_not_requested() {
        let mut ipmi = Ipmi::new(Mock {
            replies: VecDeque::from([
                (0, Ok(reply(1, 2, false))),
                (2, Ok(reply(3, 0xffff, false))),
            ]),
        });
        let mut records = ipmi.sdrs();
        assert!(records.next().unwrap().is_ok());
        assert!(matches!(
            records.next(),
            Some(Err(SdrError::UnexpectedRecordId { .. }))
        ));
        assert!(records.next().is_none());

        let mut ipmi = Ipmi::new(Mock {
            replies: VecDeque::from([(0, Ok(reply(1, 0xffff, false)))]),
        });
        assert_eq!(ipmi.sdrs().collect::<Result<Vec<_>, _>>().unwrap().len(), 1);
    }
}
