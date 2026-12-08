//! Последовательный порт для консоли карты: 2400 8N1, без flow control.
//!
//! Используется libc напрямую (termios), чтобы бинарь не тянул libudev и собирался
//! в alpine-образ без системных зависимостей.

use std::ffi::CString;
use std::io;
use std::os::unix::io::RawFd;
use std::time::{Duration, Instant};

pub struct Serial {
    fd: RawFd,
    #[allow(dead_code)]
    path: String,
}

impl Serial {
    /// Открывает порт и настраивает 2400 8N1 (raw).
    pub fn open(path: &str) -> io::Result<Self> {
        // O_RDWR | O_NOCTTY | O_NONBLOCK
        let fd = unsafe {
            let c = CString::new(path).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "путь"))?;
            libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_NONBLOCK)
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let serial = Serial { fd, path: path.to_string() };
        serial.configure()?;
        Ok(serial)
    }

    fn configure(&self) -> io::Result<()> {
        let mut tio: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(self.fd, &mut tio) } != 0 {
            return Err(io::Error::last_os_error());
        }
        unsafe {
            libc::cfmakeraw(&mut tio);
            libc::cfsetispeed(&mut tio, libc::B2400);
            libc::cfsetospeed(&mut tio, libc::B2400);
        }
        tio.c_cflag |= libc::CLOCAL | libc::CREAD;
        tio.c_cflag &= !libc::CRTSCTS;
        tio.c_cflag &= !libc::PARENB;
        tio.c_cflag &= !libc::CSTOPB;
        tio.c_cflag &= !libc::CSIZE;
        tio.c_cflag |= libc::CS8;
        tio.c_cc[libc::VMIN] = 0;
        tio.c_cc[libc::VTIME] = 0;
        if unsafe { libc::tcsetattr(self.fd, libc::TCSANOW, &tio) } != 0 {
            return Err(io::Error::last_os_error());
        }
        unsafe { libc::tcflush(self.fd, libc::TCIOFLUSH) };
        Ok(())
    }

    #[allow(dead_code)]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Пишет байты (с небольшой паузой — карта медленная).
    pub fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        let mut written = 0;
        while written < data.len() {
            let n = unsafe {
                libc::write(
                    self.fd,
                    data[written..].as_ptr() as *const libc::c_void,
                    data.len() - written,
                )
            };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::WouldBlock {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                return Err(err);
            }
            written += n as usize;
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    /// Читает всё, что пришло за `timeout`, и возвращает накопленный текст.
    #[allow(dead_code)]
    pub fn read_for(&mut self, timeout: Duration) -> String {
        let deadline = Instant::now() + timeout;
        let mut out = Vec::new();
        let mut buf = [0u8; 512];
        while Instant::now() < deadline {
            let n = unsafe {
                libc::read(self.fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
            };
            if n > 0 {
                out.extend_from_slice(&buf[..n as usize]);
            } else {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        String::from_utf8_lossy(&out).to_string()
    }

    /// Читает до появления одного из `needles` (или таймаута). Возвращает накопленный текст.
    pub fn read_until(&mut self, needles: &[&str], timeout: Duration) -> (String, Option<String>) {
        let deadline = Instant::now() + timeout;
        let mut out = String::new();
        let mut buf = [0u8; 512];
        while Instant::now() < deadline {
            let n = unsafe {
                libc::read(self.fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
            };
            if n > 0 {
                out.push_str(&String::from_utf8_lossy(&buf[..n as usize]));
                let lower = out.to_ascii_lowercase();
                for needle in needles {
                    if lower.contains(&needle.to_ascii_lowercase()) {
                        return (out, Some((*needle).to_string()));
                    }
                }
            } else {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        (out, None)
    }

    /// Отправляет строку с `\r` посимвольно (карта теряет символы при быстрой отправке).
    pub fn send_line(&mut self, line: &str) {
        for ch in line.chars() {
            let mut buf = [0u8; 4];
            let bytes = ch.encode_utf8(&mut buf).as_bytes();
            let _ = self.write_all(bytes);
        }
        let _ = self.write_all(b"\r");
    }
}

impl Drop for Serial {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.fd);
        }
    }
}
