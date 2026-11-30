use std::fmt::{Display, Formatter};
use std::{ffi::c_long, io, os::fd::AsFd, time::Duration};

use ipmi_rs_core::connection::NetFn;
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::io::Errno;

use crate::connection::{
    Address, IpmiConnection, Message, Request, RequestTargetAddress, Response,
};

#[repr(C)]
#[derive(Debug)]
struct IpmiMessage {
    netfn: u8,
    cmd: u8,
    data_len: u16,
    data: *mut u8,
}

impl IpmiMessage {
    fn log(&self, level: log::Level, data: &[u8]) {
        log::log!(level, "  NetFn      = 0x{:02X}", self.netfn);
        log::log!(level, "  Command    = 0x{:02X}", self.cmd);
        log::log!(level, "  Data len   = {}", self.data_len);
        if !data.is_empty() {
            log::log!(level, "  Data       = {:02X?}", data);
        }
    }
}

#[repr(C)]
#[derive(Debug)]
struct IpmiRequest {
    addr: *mut u8,
    addr_len: u32,
    msg_id: c_long,
    message: IpmiMessage,
}

impl IpmiRequest {
    fn log(&self, level: log::Level, data: &[u8]) {
        log::log!(level, "  Message ID = 0x{:02X}", self.msg_id);
        self.message.log(level, data);
    }
}

#[repr(C)]
#[derive(Debug)]
struct IpmiRecv {
    recv_type: i32,
    addr: *mut u8,
    addr_len: u32,
    msg_id: c_long,
    message: IpmiMessage,
}

impl IpmiRecv {
    fn log(&self, level: log::Level, data: &[u8]) {
        log::log!(level, "  Type       = 0x{:02X}", self.recv_type);
        log::log!(level, "  Message ID = 0x{:02X}", self.msg_id);
        self.message.log(level, data);
    }
}

impl IpmiRecv {
    fn into_response(self, buffer: &[u8]) -> io::Result<Response> {
        let data = buffer
            .get(..usize::from(self.message.data_len))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "IPMI response length exceeds buffer",
                )
            })?;
        self.log(log::Level::Trace, data);
        let (netfn, cmd) = (self.message.netfn, self.message.cmd);
        if NetFn::from(netfn).response_value() != netfn {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "not an IPMI response",
            ));
        }
        let message = Message::new_raw(netfn, cmd, data.to_vec());
        Response::new(message, i64::from(self.msg_id)).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "IPMI response lacks completion code",
            )
        })
    }
}

mod ioctl {
    use super::{IpmiRecv, IpmiRequest};
    use rustix::io::Result;
    use rustix::ioctl::{self, opcode, Getter, Opcode, Setter, Updater};
    use std::os::fd::AsFd;

    const IPMI_IOC_MAGIC: u8 = b'i';
    pub(super) const RECEIVE: Opcode = opcode::read_write::<IpmiRecv>(IPMI_IOC_MAGIC, 11);
    // Linux's UAPI encodes SEND_COMMAND as _IOR despite reading the user buffer.
    pub(super) const SEND: Opcode = opcode::read::<IpmiRequest>(IPMI_IOC_MAGIC, 13);
    pub(super) const GET_ADDRESS: Opcode = opcode::read::<u32>(IPMI_IOC_MAGIC, 18);

    pub(super) fn get_address(fd: impl AsFd) -> Result<u32> {
        // SAFETY: GET_MY_ADDRESS writes one unsigned int on success.
        unsafe { ioctl::ioctl(fd, Getter::<GET_ADDRESS, u32>::new()) }
    }

    /// Both pointers in `request` must remain valid for the specified lengths
    /// until the synchronous kernel call returns. The driver reads both buffers.
    pub(super) unsafe fn send(fd: impl AsFd, request: IpmiRequest) -> Result<()> {
        // SAFETY: the caller supplies the live buffers described above.
        unsafe { ioctl::ioctl(fd, Setter::<SEND, IpmiRequest>::new(request)) }
    }

    /// Both output buffers must be writable and valid for their supplied sizes
    /// until the synchronous kernel call returns.
    pub(super) unsafe fn receive(fd: impl AsFd, recv: &mut IpmiRecv) -> Result<()> {
        // SAFETY: the caller supplies both live, exclusive output buffers.
        unsafe { ioctl::ioctl(fd, Updater::<RECEIVE, IpmiRecv>::new(recv)) }
    }
}

// Linux UAPI's generic address, large enough for every returned address type.
#[repr(C)]
struct IpmiReceiveAddr {
    ty: i32,
    channel: i16,
    data: [u8; 32],
}

fn wait_readable(fd: impl AsFd, timeout: Duration) -> io::Result<()> {
    let timeout = Timespec::try_from(timeout).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "IPMI timeout exceeds timespec range",
        )
    })?;
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    if poll(&mut fds, Some(&timeout))? == 0 {
        return Err(Errno::AGAIN.into());
    }
    let events = fds[0].revents();
    if events.contains(PollFlags::IN) {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "IPMI device not readable: {events:?}"
        )))
    }
}

#[repr(C)]
enum IpmiAddr {
    SysIface(IpmiSysIfaceAddr),
    Ipmb(IpmiIpmbAddr),
}

impl IpmiAddr {
    fn ptr(&mut self) -> *mut u8 {
        match self {
            IpmiAddr::SysIface(ref mut bmc_addr) => std::ptr::addr_of_mut!(*bmc_addr) as *mut u8,
            IpmiAddr::Ipmb(ref mut ipmb_addr) => std::ptr::addr_of_mut!(*ipmb_addr) as *mut u8,
        }
    }
    fn size(&self) -> u32 {
        match self {
            IpmiAddr::SysIface(_) => core::mem::size_of::<IpmiSysIfaceAddr>() as u32,
            IpmiAddr::Ipmb(_) => core::mem::size_of::<IpmiIpmbAddr>() as u32,
        }
    }
}

impl From<RequestTargetAddress> for IpmiAddr {
    fn from(value: RequestTargetAddress) -> Self {
        match value {
            RequestTargetAddress::Bmc(lun) => {
                IpmiAddr::SysIface(IpmiSysIfaceAddr::bmc(lun.value()))
            }
            RequestTargetAddress::BmcOrIpmb(addr, channel, lun) => IpmiAddr::Ipmb(
                IpmiIpmbAddr::new(channel.value() as i16, addr.0, lun.value()),
            ),
        }
    }
}

impl Display for IpmiAddr {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            IpmiAddr::SysIface(addr) => {
                write!(f, "System interface (LUN: {})", addr.lun)
            }
            IpmiAddr::Ipmb(addr) => {
                write!(
                    f,
                    "IPMB target (Channel: {}, Target: {}, LUN: {})",
                    addr.channel, addr.target_addr, addr.lun
                )
            }
        }
    }
}

#[repr(C)]
#[derive(Clone, Debug, PartialEq)]
pub struct IpmiSysIfaceAddr {
    ty: i32,
    channel: i16,
    lun: u8,
}

#[repr(C)]
#[derive(Clone, Debug, PartialEq)]
pub struct IpmiIpmbAddr {
    ty: i32,
    channel: i16,
    target_addr: u8,
    lun: u8,
}

impl IpmiIpmbAddr {
    const IPMI_IPMB_ADDR_TYPE: i32 = 0x01;

    pub const fn new(channel: i16, target_addr: u8, lun: u8) -> Self {
        Self {
            ty: Self::IPMI_IPMB_ADDR_TYPE,
            channel,
            target_addr,
            lun,
        }
    }
}

impl IpmiSysIfaceAddr {
    const IPMI_SYSTEM_INTERFACE_ADDR_TYPE: i32 = 0x0c;
    const IPMI_BMC_CHANNEL: i16 = 0xf;

    pub const fn bmc(lun: u8) -> Self {
        Self {
            ty: Self::IPMI_SYSTEM_INTERFACE_ADDR_TYPE,
            channel: Self::IPMI_BMC_CHANNEL,
            lun,
        }
    }
}

pub struct File {
    inner: std::fs::File,
    recv_timeout: Duration,
    seq: c_long,
    my_addr: Address,
}

impl File {
    pub fn new(path: impl AsRef<std::path::Path>, recv_timeout: Duration) -> io::Result<Self> {
        let inner = std::fs::File::open(path)?;

        let my_addr = match Self::load_my_address_from_file(&inner) {
            Ok(addr) => addr,
            Err(e) => {
                log::warn!("Failed to get local address, defaulting to 0x20: {:?}", e);
                Address(0x20)
            }
        };

        Ok(Self {
            inner,
            recv_timeout,
            seq: -1,
            my_addr,
        })
    }

    /// Update the receive timeout before issuing the next command.
    pub fn set_recv_timeout(&mut self, timeout: Duration) {
        self.recv_timeout = timeout;
    }

    fn load_my_address_from_file(file: &std::fs::File) -> io::Result<Address> {
        let my_addr = ioctl::get_address(file)?;
        if let Ok(addr) = u8::try_from(my_addr) {
            Ok(Address(addr))
        } else {
            Err(io::Error::other(format!(
                "ipmi_get_my_address returned non-u8 address: {my_addr}"
            )))
        }
    }
}

impl IpmiConnection for File {
    type SendError = io::Error;
    type RecvError = io::Error;
    type Error = io::Error;

    fn send(&mut self, request: &mut Request) -> io::Result<()> {
        let mut addr: IpmiAddr = match request.target() {
            RequestTargetAddress::BmcOrIpmb(a, _, lun) if a == self.my_addr => {
                RequestTargetAddress::Bmc(lun)
            }
            x => x,
        }
        .into();

        let netfn = request.netfn_raw();
        let cmd = request.cmd();
        let data = request.data_mut();

        let data_len = u16::try_from(data.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "IPMI request exceeds u16 length",
            )
        })?;
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;

        log::debug!("Sending request (netfn: 0x{netfn:02X}, cmd: 0x{cmd:02X}) to {addr}");
        let ipmi_message = IpmiMessage {
            netfn,
            cmd,
            data_len,
            data: std::ptr::null_mut(),
        };
        let addr_len = addr.size();
        let mut request = IpmiRequest {
            addr: addr.ptr(),
            addr_len,
            msg_id: seq,
            message: ipmi_message,
        };

        request.log(log::Level::Trace, data);
        request.message.data = data.as_mut_ptr();

        // SAFETY: `addr` and `data` remain live for the synchronous send.
        unsafe { ioctl::send(&self.inner, request)? };

        Ok(())
    }

    fn recv(&mut self) -> io::Result<Response> {
        let start = std::time::Instant::now();

        let mut addr = IpmiReceiveAddr {
            ty: 0,
            channel: 0,
            data: [0; 32],
        };

        let mut response_data = [0u8; 1024];

        let response_data_len = response_data.len() as u16;
        let response_data_ptr = response_data.as_mut_ptr();

        let mut recv = IpmiRecv {
            addr: std::ptr::addr_of_mut!(addr).cast(),
            addr_len: core::mem::size_of::<IpmiReceiveAddr>() as u32,
            msg_id: 0,
            recv_type: 0,
            message: IpmiMessage {
                netfn: 0,
                cmd: 0,
                data_len: response_data_len,
                data: response_data_ptr,
            },
        };

        // Poll the device for available data.
        //
        // As of 2026-01-14, the linux driver tracks state for our
        // `fd`, so any data received here will be in response to
        // command we have sent.
        //
        // Ref: https://github.com/datdenkikniet/ipmi-rs/issues/39#issuecomment-3747421945
        if let Err(error) = wait_readable(&self.inner, self.recv_timeout) {
            log::warn!(
                "IPMI wait failed after {} ms: {error}",
                start.elapsed().as_millis()
            );
            return Err(error);
        }

        // SAFETY: both receive buffers remain writable and live until the call
        // returns. The response is decoded from the owned slice, not its raw pointer.
        unsafe { ioctl::receive(&self.inner, &mut recv)? };
        log::debug!("Received response after {} ms", start.elapsed().as_millis());
        let response = recv.into_response(&response_data)?;
        if response.seq() != i64::from(self.seq) {
            return Err(io::Error::other(format!(
                "Invalid sequence number on response. Expected {}, got {}",
                self.seq,
                response.seq()
            )));
        }
        Ok(response)
    }

    fn send_recv(&mut self, request: &mut Request) -> io::Result<Response> {
        self.send(request)?;

        self.recv()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::mem::{offset_of, size_of};
    use std::os::unix::net::UnixStream;

    // Compared by the patch-family gate with the installed Linux UAPI header.
    #[test]
    fn kernel_abi_layout() {
        println!(
            "IPMI_ABI {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
            size_of::<IpmiMessage>(),
            size_of::<IpmiRequest>(),
            size_of::<IpmiRecv>(),
            size_of::<IpmiReceiveAddr>(),
            size_of::<IpmiSysIfaceAddr>(),
            size_of::<IpmiIpmbAddr>(),
            offset_of!(IpmiMessage, data_len),
            offset_of!(IpmiMessage, data),
            offset_of!(IpmiRequest, addr_len),
            offset_of!(IpmiRequest, msg_id),
            offset_of!(IpmiRequest, message),
            offset_of!(IpmiRecv, addr),
            offset_of!(IpmiRecv, addr_len),
            offset_of!(IpmiRecv, msg_id),
            offset_of!(IpmiRecv, message),
            offset_of!(IpmiReceiveAddr, data),
            offset_of!(IpmiSysIfaceAddr, lun),
            offset_of!(IpmiIpmbAddr, target_addr),
            ioctl::SEND,
            ioctl::RECEIVE,
            ioctl::GET_ADDRESS
        );
    }

    fn received(netfn: u8, len: u16) -> IpmiRecv {
        IpmiRecv {
            recv_type: 1,
            addr: std::ptr::null_mut(),
            addr_len: 0,
            msg_id: 23,
            message: IpmiMessage {
                netfn,
                cmd: 1,
                data_len: len,
                data: std::ptr::null_mut(),
            },
        }
    }

    #[test]
    fn response_decoding_uses_the_owned_buffer_not_the_kernel_pointer() {
        let buffer = [0, 0x12, 0x34, 0xff];
        let response = received(7, 3).into_response(&buffer).unwrap();
        assert_eq!(response.seq(), 23);
        assert_eq!(response.cc(), 0);
        assert_eq!(response.data(), &[0x12, 0x34]);
        for (netfn, len) in [(7, 5), (7, 0), (6, 3)] {
            assert_eq!(
                received(netfn, len)
                    .into_response(&buffer)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[test]
    fn poll_distinguishes_timeout_and_readable_data() {
        let (reader, mut writer) = UnixStream::pair().unwrap();
        assert_eq!(
            wait_readable(&reader, Duration::ZERO).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        writer.write_all(&[1]).unwrap();
        wait_readable(&reader, Duration::ZERO).unwrap();
    }

    #[test]
    fn invalid_ioctl_device_preserves_errno() {
        let file = std::fs::File::open("/dev/null").unwrap();
        assert_eq!(ioctl::get_address(file).unwrap_err(), Errno::NOTTY);
    }
}
