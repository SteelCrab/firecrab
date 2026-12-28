use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::unix::fs::FileExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rustix::fs::{SealFlags, fcntl_add_seals, fcntl_get_seals};
use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};
use wayland_server::protocol::{
    wl_buffer::WlBuffer,
    wl_shm::{self, Format, WlShm},
    wl_shm_pool::{self, WlShmPool},
};
use wayland_server::{DisplayHandle, Resource, WEnum};

use crate::Server;
use crate::picture::{Area, Image};

pub fn register(h: &DisplayHandle) {
    h.create_global::<Server, WlShm, _>(1, ());
}

global!(WlShm, |_state, shm| {
    shm.format(Format::Argb8888);
    shm.format(Format::Xrgb8888);
});

struct Pool {
    file: File,
    sealed: bool,
    len: AtomicUsize,
}

impl Pool {
    fn new(file: File) -> Self {
        let sealed = fcntl_add_seals(&file, SealFlags::SHRINK).is_ok()
            || fcntl_get_seals(&file).is_ok_and(|f| f.contains(SealFlags::SHRINK));
        Self {
            file,
            sealed,
            len: AtomicUsize::new(0),
        }
    }

    fn grow(&self, size: i32) -> bool {
        if size <= 0
            || (size as usize) < self.len.load(Ordering::Relaxed)
            || !self
                .file
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() >= size as u64)
        {
            return false;
        }
        self.len.store(size as usize, Ordering::Relaxed);
        true
    }
}

#[derive(Clone)]
pub(crate) struct Buffer {
    pool: Arc<Pool>,
    pub w: i32,
    pub h: i32,
    offset: usize,
    stride: usize,
    opaque: bool,
}

impl Buffer {
    fn valid(&self) -> bool {
        let (Ok(w), Ok(h)) = (u16::try_from(self.w), u16::try_from(self.h)) else {
            return false;
        };
        if fc_wire::pixels(w, h).is_err() || self.stride < w as usize * 4 {
            return false;
        }
        self.stride
            .checked_mul(h as usize)
            .and_then(|n| self.offset.checked_add(n))
            .is_some_and(|end| end <= self.pool.len.load(Ordering::Relaxed))
    }

    pub fn copy(&self, image: &mut Image, damage: &[Area]) -> io::Result<()> {
        if !self.valid() {
            return Err(ErrorKind::InvalidData.into());
        }
        if damage.is_empty() {
            return Ok(());
        }
        let len = self.pool.len.load(Ordering::Relaxed);
        // SAFETY: The shrink seal precedes the file size check in grow. The
        // mapping is read-only and no reference to client memory is created.
        let map = if self.pool.sealed {
            unsafe {
                mmap(
                    std::ptr::null_mut(),
                    len,
                    ProtFlags::READ,
                    MapFlags::SHARED,
                    &self.pool.file,
                    0,
                )
            }
            .ok()
        } else {
            None
        };
        let result = damage.iter().try_for_each(|area| {
            let clip = area.clip(image.bounds());
            if clip.empty() {
                return Ok(());
            }
            self.rows(image, clip, map)
        });
        if let Some(ptr) = map {
            // SAFETY: The only mapping created above, after its last use.
            unsafe {
                munmap(ptr, len)?;
            }
        }
        result
    }

    fn rows(
        &self,
        image: &mut Image,
        clip: Area,
        map: Option<*mut std::ffi::c_void>,
    ) -> io::Result<()> {
        for y in clip.y..clip.bottom() {
            let start = ((y * image.w + clip.x) * 4) as usize;
            let row = &mut image.bytes[start..start + clip.w as usize * 4];
            let offset = self.offset + y as usize * self.stride + clip.x as usize * 4;
            if let Some(ptr) = map {
                // SAFETY: valid() bounds every row in the pool, clip bounds
                // the columns and the destination is private storage.
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        ptr.cast::<u8>().add(offset),
                        row.as_mut_ptr(),
                        row.len(),
                    );
                }
            } else {
                self.pool.file.read_exact_at(row, offset as u64)?;
            }
            if self.opaque {
                for px in row.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
        }
        Ok(())
    }
}

requests!(WlShm, (), |_s, shm, req, _d, init| {
    if let wl_shm::Request::CreatePool { id, fd, size } = req {
        let pool = Arc::new(Pool::new(fd.into()));
        let good = pool.grow(size);
        init.init(id, pool);
        if !good {
            shm.post_error(wl_shm::Error::InvalidFd, "invalid pool");
        }
    }
});

requests!(WlShmPool, Arc<Pool>, |_s, object, req, pool, init| {
    match req {
        wl_shm_pool::Request::CreateBuffer {
            id,
            offset,
            width,
            height,
            stride,
            format,
        } => {
            let b = Buffer {
                pool: pool.clone(),
                w: width,
                h: height,
                offset: offset as usize,
                stride: stride as usize,
                opaque: format == WEnum::Value(Format::Xrgb8888),
            };
            let good = b.valid();
            init.init(id, b);
            if !matches!(format, WEnum::Value(Format::Xrgb8888 | Format::Argb8888)) {
                object.post_error(wl_shm::Error::InvalidFormat, "invalid format");
            } else if !good {
                object.post_error(wl_shm::Error::InvalidStride, "invalid buffer");
            }
        }
        wl_shm_pool::Request::Resize { size } if !pool.grow(size) => {
            object.post_error(wl_shm::Error::InvalidFd, "invalid pool size")
        }
        _ => {}
    }
});

requests!(WlBuffer, Buffer, |_s, _o, _r, _d, _i| {});
