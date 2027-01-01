use std::ffi::{c_char, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crate::image_info::probe_bytes;
use crate::raster::{
    render_fit_rgba_controlled, render_fit_rgba_encoded_controlled, RenderedRgba, StillCoreRaster,
    StillCoreRenderLimits, STILL_CORE_ERROR_CANCELLED, STILL_CORE_PANIC_GUARDED,
};
use crate::{STILL_CORE_ERROR_NULL_POINTER, STILL_CORE_OK};

pub const STILL_CORE_JOB_RUNNING: u32 = 0;
pub const STILL_CORE_JOB_SUCCEEDED: u32 = 1;
pub const STILL_CORE_JOB_CANCELLED: u32 = 2;
pub const STILL_CORE_JOB_FAILED: u32 = 3;
pub const STILL_CORE_ERROR_THREAD_START: i32 = -12;

/// Dart 只能持有的不透明作业句柄。实际对象由 Box<JobHandle> 管理，FFI
/// 调用方不能解引用或自行分配。
#[repr(C)]
pub struct StillCoreJob {
    _private: [u8; 0],
}

/// 非阻塞轮询结果。C 布局与 Dart 侧的扁平 Struct 一致。
#[repr(C)]
#[derive(Debug)]
pub struct StillCoreJobPoll {
    pub state: u32,
    pub error_code: i32,
    pub raster: StillCoreRaster,
}

impl StillCoreJobPoll {
    const fn running() -> Self {
        Self {
            state: STILL_CORE_JOB_RUNNING,
            error_code: 0,
            raster: StillCoreRaster::empty(),
        }
    }
}

struct JobHandle {
    cancelled: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<RenderedRgba, i32>>>,
    max_output_bytes: usize,
}

impl JobHandle {
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    fn finish(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for JobHandle {
    fn drop(&mut self) {
        self.cancel();
        self.finish();
    }
}

/// 在 Rust 管理的后台线程开始目标框渲染。返回后立即进行文件读取、JPEG
/// reduced-IDCT 或 PNG 解码、SIMD 缩放与方向校正；Dart 用 poll 取结果。
///
/// # Safety
/// path 是 NUL 结尾 UTF-8；limits 可空（使用默认）；out_job 必须可写。
#[no_mangle]
pub unsafe extern "C" fn still_core_job_start_fit_rgba(
    path_utf8: *const c_char,
    max_width: u32,
    max_height: u32,
    limits: *const StillCoreRenderLimits,
    out_job: *mut *mut StillCoreJob,
) -> i32 {
    if out_job.is_null() {
        return STILL_CORE_ERROR_NULL_POINTER;
    }
    out_job.write(ptr::null_mut());
    if path_utf8.is_null() {
        return STILL_CORE_ERROR_NULL_POINTER;
    }
    if max_width == 0 || max_height == 0 || max_width > 16_384 || max_height > 16_384 {
        return crate::STILL_CORE_ERROR_PIXEL_LIMIT;
    }
    let Ok(path) = CStr::from_ptr(path_utf8).to_str().map(str::to_owned) else {
        return -2;
    };
    let limits = if limits.is_null() {
        StillCoreRenderLimits::default()
    } else {
        *limits
    };
    if limits.max_compressed_bytes == 0
        || limits.max_decoded_bytes == 0
        || limits.max_output_bytes == 0
    {
        return crate::STILL_CORE_ERROR_PIXEL_LIMIT;
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let thread_cancel = Arc::clone(&cancelled);
    let worker = thread::Builder::new()
        .name("still_core_render".to_owned())
        .spawn(move || {
            match catch_unwind(AssertUnwindSafe(|| {
                render_fit_rgba_controlled(
                    &path,
                    max_width,
                    max_height,
                    limits,
                    Some(&thread_cancel),
                )
            })) {
                Ok(result) => result,
                Err(_) => Err(STILL_CORE_PANIC_GUARDED),
            }
        });
    let Ok(worker) = worker else {
        return STILL_CORE_ERROR_THREAD_START;
    };
    let handle = Box::new(JobHandle {
        cancelled,
        worker: Some(worker),
        max_output_bytes: limits.max_output_bytes,
    });
    out_job.write(Box::into_raw(handle).cast::<StillCoreJob>());
    STILL_CORE_OK
}

/// 从调用方已经读入的编码字节启动同一目标框作业。函数返回前把输入复制到
/// Rust 自有缓冲；返回后 Dart 可立即释放原指针，后台线程不借用它。
///
/// # Safety
/// encoded 必须指向 data_len 个可读字节；limits 可空（使用默认）；out_job 可写。
#[no_mangle]
pub unsafe extern "C" fn still_core_job_start_fit_rgba_bytes(
    encoded: *const u8,
    data_len: usize,
    max_width: u32,
    max_height: u32,
    limits: *const StillCoreRenderLimits,
    out_job: *mut *mut StillCoreJob,
) -> i32 {
    if out_job.is_null() {
        return STILL_CORE_ERROR_NULL_POINTER;
    }
    out_job.write(ptr::null_mut());
    if encoded.is_null() {
        return STILL_CORE_ERROR_NULL_POINTER;
    }
    if data_len == 0 {
        return -6;
    }
    if max_width == 0 || max_height == 0 || max_width > 16_384 || max_height > 16_384 {
        return crate::STILL_CORE_ERROR_PIXEL_LIMIT;
    }
    let limits = if limits.is_null() {
        StillCoreRenderLimits::default()
    } else {
        *limits
    };
    if limits.max_compressed_bytes == 0
        || limits.max_decoded_bytes == 0
        || limits.max_output_bytes == 0
        || data_len as u64 > limits.max_compressed_bytes
    {
        return crate::STILL_CORE_ERROR_PIXEL_LIMIT;
    }
    let input = std::slice::from_raw_parts(encoded, data_len);
    let mut owned = Vec::new();
    if owned.try_reserve_exact(data_len).is_err() {
        return crate::STILL_CORE_ERROR_PIXEL_LIMIT;
    }
    owned.extend_from_slice(input);
    let cancelled = Arc::new(AtomicBool::new(false));
    let thread_cancel = Arc::clone(&cancelled);
    let worker = thread::Builder::new()
        .name("still_core_render_bytes".to_owned())
        .spawn(move || {
            match catch_unwind(AssertUnwindSafe(|| {
                let probed = probe_bytes(&owned).map_err(|error| error.code())?;
                render_fit_rgba_encoded_controlled(
                    &owned,
                    probed,
                    max_width,
                    max_height,
                    limits,
                    Some(&thread_cancel),
                )
            })) {
                Ok(result) => result,
                Err(_) => Err(STILL_CORE_PANIC_GUARDED),
            }
        });
    let Ok(worker) = worker else {
        return STILL_CORE_ERROR_THREAD_START;
    };
    let handle = Box::new(JobHandle {
        cancelled,
        worker: Some(worker),
        max_output_bytes: limits.max_output_bytes,
    });
    out_job.write(Box::into_raw(handle).cast::<StillCoreJob>());
    STILL_CORE_OK
}

/// 请求协作取消。函数立即返回；JPEG 在 MCU 行之间检查，PNG 当前只能在
/// 一帧完成后检查，调用方不应因 cancel 返回就假定线程已经结束。
///
/// # Safety
/// job 必须是本库返回且未释放的句柄，或空指针。
#[no_mangle]
pub unsafe extern "C" fn still_core_job_cancel(job: *mut StillCoreJob) {
    if job.is_null() {
        return;
    }
    (&*(job.cast::<JobHandle>())).cancel();
}

/// 非阻塞查询一次状态。成功时所有权转移为 out.poll.raster；后续必须调用
/// still_core_raster_free。失败或取消不返回像素。
///
/// # Safety
/// job 必须有效且未释放；out 必须可写。不可并发调用同一 job。
#[no_mangle]
pub unsafe extern "C" fn still_core_job_poll(
    job: *mut StillCoreJob,
    out: *mut StillCoreJobPoll,
) -> i32 {
    if job.is_null() || out.is_null() {
        return STILL_CORE_ERROR_NULL_POINTER;
    }
    out.write(StillCoreJobPoll::running());
    let handle = &mut *(job.cast::<JobHandle>());
    let Some(worker) = handle.worker.as_ref() else {
        return STILL_CORE_OK;
    };
    if !worker.is_finished() {
        return STILL_CORE_OK;
    }
    let worker = handle.worker.take().expect("checked above");
    match worker.join() {
        Ok(Ok(rendered)) => {
            match StillCoreRaster::from_rgba(
                rendered.pixels,
                rendered.width,
                rendered.height,
                handle.max_output_bytes,
            ) {
                Ok(raster) => {
                    out.write(StillCoreJobPoll {
                        state: STILL_CORE_JOB_SUCCEEDED,
                        error_code: 0,
                        raster,
                    });
                }
                Err(code) => {
                    out.write(StillCoreJobPoll {
                        state: STILL_CORE_JOB_FAILED,
                        error_code: code,
                        raster: StillCoreRaster::empty(),
                    });
                }
            }
        }
        Ok(Err(code)) if code == STILL_CORE_ERROR_CANCELLED => {
            out.write(StillCoreJobPoll {
                state: STILL_CORE_JOB_CANCELLED,
                error_code: code,
                raster: StillCoreRaster::empty(),
            });
        }
        Ok(Err(code)) => {
            out.write(StillCoreJobPoll {
                state: STILL_CORE_JOB_FAILED,
                error_code: code,
                raster: StillCoreRaster::empty(),
            });
        }
        Err(_) => {
            out.write(StillCoreJobPoll {
                state: STILL_CORE_JOB_FAILED,
                error_code: STILL_CORE_PANIC_GUARDED,
                raster: StillCoreRaster::empty(),
            });
        }
    }
    STILL_CORE_OK
}

/// 取消尚未完成的工作、等待线程退出并销毁句柄。可处理已经成功的作业；
/// 已经转移给调用方的 raster 不归 job 所有。
///
/// # Safety
/// job 必须是本库返回且尚未释放的句柄；重复调用同一非空指针不安全。
#[no_mangle]
pub unsafe extern "C" fn still_core_job_free(job: *mut StillCoreJob) {
    if job.is_null() {
        return;
    }
    drop(Box::from_raw(job.cast::<JobHandle>()));
}

/// 释放 still_core_job_poll 成功结果中的 raster。Dart 的扁平轮询结构不能
/// 直接传给通用 raster_free，因此由 Rust 在正确的字段偏移上完成所有权回收。
///
/// # Safety
/// out 必须仍指向一次成功 poll 所使用的可写结构。
#[no_mangle]
pub unsafe extern "C" fn still_core_job_poll_free_raster(out: *mut StillCoreJobPoll) {
    if out.is_null() {
        return;
    }
    crate::raster::still_core_raster_free(&mut (*out).raster);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn bytes_job_owns_copied_input_and_returns_fitted_rgba() {
        let mut encoded = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/photos/ocean.jpg"),
        )
        .unwrap();
        let mut handle = ptr::null_mut();
        let status = unsafe {
            still_core_job_start_fit_rgba_bytes(
                encoded.as_ptr(),
                encoded.len(),
                935,
                623,
                ptr::null(),
                &mut handle,
            )
        };
        assert_eq!(status, STILL_CORE_OK);
        assert!(!handle.is_null());
        // 启动返回后立即破坏并丢弃 Dart 等价输入，验证作业拥有独立副本。
        encoded.fill(0);
        drop(encoded);

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut output: StillCoreJobPoll = unsafe { std::mem::zeroed() };
        loop {
            let poll_status = unsafe { still_core_job_poll(handle, &mut output) };
            assert_eq!(poll_status, STILL_CORE_OK);
            if output.state != STILL_CORE_JOB_RUNNING {
                break;
            }
            assert!(Instant::now() < deadline, "bytes job timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            output.state, STILL_CORE_JOB_SUCCEEDED,
            "error={}",
            output.error_code
        );
        let raster = &output.raster;
        assert!(!raster.is_empty());
        assert_eq!(raster.height, 623);
        assert!((900..=935).contains(&raster.width));
        assert_eq!(raster.stride, raster.width * 4);
        assert_eq!(
            raster.data_len,
            raster.stride as usize * raster.height as usize
        );
        unsafe {
            still_core_job_poll_free_raster(&mut output);
            still_core_job_free(handle);
        }
    }
}
