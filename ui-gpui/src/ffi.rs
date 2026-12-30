//! Thin safe Rust FFI bridge directly over `core/include/ossup.h`.

use std::ffi::{CStr, CString};
use std::os::raw::c_char;

#[repr(C)]
struct OssupAccountRaw {
    name: [c_char; 64],
    access_key_id: [c_char; 128],
    access_key_secret: [c_char; 128],
    endpoint: [c_char; 128],
}

#[repr(C)]
struct OssupCfgRaw {
    access_key_id: [c_char; 128],
    access_key_secret: [c_char; 128],
    endpoint: [c_char; 128],
    bucket: [c_char; 128],
    prefix: [c_char; 256],
    ossutil_path: [c_char; 512],
    jobs: u32,
    parallel: u32,
    part_size_mb: u32,
    max_tasks: u32,
    remember: bool,
    cli_creds: bool,
    direct: bool,
    accounts: *mut OssupAccountRaw,
    account_count: usize,
}

#[repr(C)]
struct OssupBucketRaw {
    name: [c_char; 128],
    location: [c_char; 64],
    storage_class: [c_char; 32],
    extranet_endpoint: [c_char; 128],
    creation_date: [c_char; 32],
}

#[repr(C)]
struct OssupBucketListRaw {
    items: *mut OssupBucketRaw,
    len: usize,
    cap: usize,
    next_marker: [c_char; 256],
    truncated: bool,
}

#[repr(C)]
struct OssupObjectRaw {
    key: *mut c_char,
    size: u64,
    modified: [c_char; 32],
    storage_class: [c_char; 32],
    is_dir: bool,
}

#[repr(C)]
struct OssupObjectListRaw {
    items: *mut OssupObjectRaw,
    len: usize,
    cap: usize,
    next_token: [c_char; 512],
    truncated: bool,
}

#[repr(C)]
struct OssupClientRaw {
    _private: [u8; 0],
}

#[repr(C)]
struct OssupZipRaw {
    _private: [u8; 0],
}

#[repr(C)]
struct OssupDirectTunnelRaw {
    _private: [u8; 0],
}

#[repr(C)]
struct OssupStreamProxyRaw {
    _private: [u8; 0],
}

#[repr(C)]
struct OssupMediaRaw {
    _private: [u8; 0],
}

#[repr(C)]
struct OssupMediaStateRaw {
    time_pos: f64,
    duration: f64,
    volume: f64,
    video_w: u32,
    video_h: u32,
    paused: bool,
    eof: bool,
    has_video: bool,
    frame_ready: bool,
}

#[repr(C)]
struct OssupTransferRaw {
    _private: [u8; 0],
}

#[repr(C)]
struct OssupTransferReqRaw {
    source: *const c_char,
    target: *const c_char,
    ossutil_path: *const c_char,
    proxy_url: *const c_char,
    jobs: u32,
    parallel: u32,
    part_size_mb: u32,
    recursive: bool,
}

#[repr(C)]
struct OssupTransferStatusRaw {
    state: i32,
    percent: f64,
    ok_num: u64,
    total_num: u64,
    exit_code: i32,
    speed: [c_char; 32],
    last_line: [c_char; 256],
}

#[repr(C)]
struct OssupBytesRaw {
    data: *mut u8,
    len: usize,
    total_size: u64,
    truncated: bool,
}

#[repr(C)]
struct OssupTextChunkRaw {
    data: *mut c_char,
    len: usize,
    offset: u64,
    next_offset: u64,
    total_size: u64,
    eof: bool,
    is_binary: bool,
}

#[repr(C)]
struct OssupImageInfoRaw {
    format: [c_char; 16],
    width: u32,
    height: u32,
}

#[repr(C)]
struct OssupZipEntryRaw {
    name: *mut c_char,
    comp_size: u64,
    uncomp_size: u64,
    local_hdr_off: u64,
    crc32: u32,
    method: u16,
    mod_time: u16,
    mod_date: u16,
    is_dir: bool,
}

extern "C" {
    fn ossup_cfg_init(cfg: *mut OssupCfgRaw);
    fn ossup_cfg_free(cfg: *mut OssupCfgRaw);
    fn ossup_cfg_default_path(out: *mut c_char, cap: usize) -> i32;
    fn ossup_cfg_load(path: *const c_char, out: *mut OssupCfgRaw) -> i32;
    fn ossup_cfg_save(path: *const c_char, cfg: *const OssupCfgRaw) -> i32;
    fn ossup_cfg_upsert_account(cfg: *mut OssupCfgRaw, acct: *const OssupAccountRaw) -> i32;

    fn ossup_client_create(cfg: *const OssupCfgRaw) -> *mut OssupClientRaw;
    fn ossup_client_destroy(c: *mut OssupClientRaw);
    fn ossup_client_set_proxy(c: *mut OssupClientRaw, proxy_url: *const c_char) -> i32;
    fn ossup_client_set_endpoint(c: *mut OssupClientRaw, endpoint: *const c_char) -> i32;
    fn ossup_client_set_timeout(
        c: *mut OssupClientRaw,
        connect_sec: u32,
        total_sec: u32,
    ) -> i32;

    fn ossup_list_buckets(
        c: *mut OssupClientRaw,
        marker: *const c_char,
        max_keys: u32,
        out: *mut OssupBucketListRaw,
    ) -> i32;
    fn ossup_bucket_list_free(list: *mut OssupBucketListRaw);

    fn ossup_list_objects(
        c: *mut OssupClientRaw,
        bucket: *const c_char,
        prefix: *const c_char,
        token: *const c_char,
        max_keys: u32,
        out: *mut OssupObjectListRaw,
    ) -> i32;
    fn ossup_object_list_free(list: *mut OssupObjectListRaw);

    fn ossup_presign_url(
        c: *mut OssupClientRaw,
        bucket: *const c_char,
        key: *const c_char,
        expires_sec: u32,
        out_url: *mut c_char,
        cap: usize,
    ) -> i32;

    fn ossup_classify_name(name: *const c_char) -> i32;
    fn ossup_sniff_image(buf: *const u8, len: usize, out: *mut OssupImageInfoRaw) -> bool;
    fn ossup_is_binary(buf: *const u8, len: usize) -> bool;
    fn ossup_text_to_utf8(
        src: *const u8,
        len: usize,
        truncated: bool,
        out: *mut OssupBytesRaw,
    ) -> i32;

    fn ossup_fetch_bytes(
        c: *mut OssupClientRaw,
        bucket: *const c_char,
        key: *const c_char,
        offset: u64,
        max_bytes: usize,
        out: *mut OssupBytesRaw,
    ) -> i32;
    fn ossup_fetch_processed(
        c: *mut OssupClientRaw,
        bucket: *const c_char,
        key: *const c_char,
        x_oss_process: *const c_char,
        out: *mut OssupBytesRaw,
    ) -> i32;
    fn ossup_bytes_free(b: *mut OssupBytesRaw);

    fn ossup_preview_text(
        c: *mut OssupClientRaw,
        bucket: *const c_char,
        key: *const c_char,
        offset: u64,
        max_bytes: usize,
        out: *mut OssupTextChunkRaw,
    ) -> i32;
    fn ossup_text_chunk_free(chunk: *mut OssupTextChunkRaw);

    fn ossup_zip_open(
        c: *mut OssupClientRaw,
        bucket: *const c_char,
        key: *const c_char,
        known_size: u64,
        out: *mut *mut OssupZipRaw,
    ) -> i32;
    fn ossup_zip_close(z: *mut OssupZipRaw);
    fn ossup_zip_archive_size(z: *const OssupZipRaw) -> u64;
    fn ossup_zip_entry_count(z: *const OssupZipRaw) -> usize;
    fn ossup_zip_entry_at(z: *const OssupZipRaw, idx: usize) -> *const OssupZipEntryRaw;
    fn ossup_zip_read_entry(
        c: *mut OssupClientRaw,
        z: *const OssupZipRaw,
        idx: usize,
        max_bytes: usize,
        out: *mut OssupBytesRaw,
    ) -> i32;

    fn ossup_direct_start(out: *mut *mut OssupDirectTunnelRaw) -> i32;
    fn ossup_direct_stop(t: *mut OssupDirectTunnelRaw);
    fn ossup_direct_proxy_url(t: *const OssupDirectTunnelRaw) -> *const c_char;

    fn ossup_stream_proxy_start(
        cfg: *const OssupCfgRaw,
        upstream_proxy_url: *const c_char,
        out: *mut *mut OssupStreamProxyRaw,
    ) -> i32;
    fn ossup_stream_proxy_stop(p: *mut OssupStreamProxyRaw);
    fn ossup_stream_proxy_set_endpoint(
        p: *mut OssupStreamProxyRaw,
        endpoint: *const c_char,
    ) -> i32;
    fn ossup_stream_proxy_register(
        p: *mut OssupStreamProxyRaw,
        bucket: *const c_char,
        key: *const c_char,
        known_size: u64,
        out_url: *mut c_char,
        cap: usize,
    ) -> i32;

    fn ossup_media_available() -> bool;
    fn ossup_media_create(audio_only: bool, out: *mut *mut OssupMediaRaw) -> i32;
    fn ossup_media_destroy(m: *mut OssupMediaRaw);
    fn ossup_media_open(m: *mut OssupMediaRaw, url: *const c_char) -> i32;
    fn ossup_media_set_pause(m: *mut OssupMediaRaw, paused: bool) -> i32;
    fn ossup_media_seek(m: *mut OssupMediaRaw, seconds: f64) -> i32;
    fn ossup_media_set_volume(m: *mut OssupMediaRaw, vol_0_100: f64) -> i32;
    fn ossup_media_poll(m: *mut OssupMediaRaw, out: *mut OssupMediaStateRaw) -> i32;
    fn ossup_media_render_bgra(
        m: *mut OssupMediaRaw,
        width: u32,
        height: u32,
        bgra_buf: *mut u8,
        buf_cap: usize,
    ) -> i32;

    fn ossup_transfer_start(
        cfg: *const OssupCfgRaw,
        req: *const OssupTransferReqRaw,
        out: *mut *mut OssupTransferRaw,
    ) -> i32;
    fn ossup_transfer_poll(x: *mut OssupTransferRaw, out: *mut OssupTransferStatusRaw) -> i32;
    fn ossup_transfer_cancel(x: *mut OssupTransferRaw) -> i32;
    fn ossup_transfer_destroy(x: *mut OssupTransferRaw);

    fn ossup_ossutil_mkdir(
        cfg: *const OssupCfgRaw,
        ossutil_path: *const c_char,
        proxy_url: *const c_char,
        oss_uri: *const c_char,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> i32;
    fn ossup_ossutil_rm(
        cfg: *const OssupCfgRaw,
        ossutil_path: *const c_char,
        proxy_url: *const c_char,
        oss_uri: *const c_char,
        recursive: bool,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> i32;
}

#[derive(Clone, Debug)]
pub struct Account {
    pub name: String,
    pub access_key_id: String,
    pub access_key_secret: String,
    pub endpoint: String,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub access_key_id: String,
    pub access_key_secret: String,
    pub endpoint: String,
    pub ossutil_path: String,
    pub jobs: u32,
    pub parallel: u32,
    pub part_size_mb: u32,
    pub direct: bool,
    pub accounts: Vec<Account>,
}

#[derive(Clone, Debug)]
pub struct Bucket {
    pub name: String,
    pub location: String,
    pub storage_class: String,
    pub extranet_endpoint: String,
    pub creation_date: String,
}

#[derive(Clone, Debug)]
pub struct OssItem {
    pub name: String,
    pub key: String,
    pub size: u64,
    pub modified: String,
    pub storage_class: String,
    pub is_dir: bool,
}

#[derive(Clone, Debug)]
pub struct PageResult {
    pub items: Vec<OssItem>,
    pub next_token: String,
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewKind {
    Binary,
    Text,
    Code,
    Markdown,
    Csv,
    Image,
    Zip,
    Video,
    Audio,
}

#[derive(Clone, Debug)]
pub struct ImageInfo {
    pub format: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub struct FetchedBytes {
    pub data: Vec<u8>,
    pub total_size: u64,
    pub truncated: bool,
}

#[derive(Clone, Debug)]
pub struct TextChunk {
    pub text: String,
    pub next_offset: u64,
    pub total_size: u64,
    pub eof: bool,
    pub is_binary: bool,
}

#[derive(Clone, Debug)]
pub struct ZipEntry {
    pub index: usize,
    pub name: String,
    pub uncomp_size: u64,
    pub is_dir: bool,
}

pub struct OssZip {
    ptr: *mut OssupZipRaw,
}

unsafe impl Send for OssZip {}
unsafe impl Sync for OssZip {}

impl Drop for OssZip {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { ossup_zip_close(self.ptr) };
        }
    }
}

impl OssZip {
    pub fn archive_size(&self) -> u64 {
        unsafe { ossup_zip_archive_size(self.ptr) }
    }

    pub fn entries(&self) -> Vec<ZipEntry> {
        let count = unsafe { ossup_zip_entry_count(self.ptr) };
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let e = unsafe { ossup_zip_entry_at(self.ptr, i) };
            if e.is_null() {
                continue;
            }
            let raw = unsafe { &*e };
            let name = if raw.name.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(raw.name) }
                    .to_string_lossy()
                    .into_owned()
            };
            out.push(ZipEntry {
                index: i,
                name,
                uncomp_size: raw.uncomp_size,
                is_dir: raw.is_dir,
            });
        }
        out
    }
}

pub fn classify_name(name: &str) -> PreviewKind {
    let Ok(c_name) = CString::new(name) else {
        return PreviewKind::Binary;
    };
    match unsafe { ossup_classify_name(c_name.as_ptr()) } {
        1 => PreviewKind::Text,
        2 => PreviewKind::Code,
        3 => PreviewKind::Markdown,
        4 => PreviewKind::Csv,
        5 => PreviewKind::Image,
        6 => PreviewKind::Zip,
        7 => PreviewKind::Video,
        8 => PreviewKind::Audio,
        _ => PreviewKind::Binary,
    }
}

pub fn sniff_image(buf: &[u8]) -> Option<ImageInfo> {
    let mut raw: OssupImageInfoRaw = unsafe { std::mem::zeroed() };
    let ok = unsafe { ossup_sniff_image(buf.as_ptr(), buf.len(), &mut raw) };
    if !ok {
        return None;
    }
    Some(ImageInfo {
        format: c_arr(&raw.format),
        width: raw.width,
        height: raw.height,
    })
}

pub fn is_binary_bytes(buf: &[u8]) -> bool {
    unsafe { ossup_is_binary(buf.as_ptr(), buf.len()) }
}

pub fn utf8_safe_text(buf: &[u8], truncated: bool) -> String {
    let mut raw: OssupBytesRaw = unsafe { std::mem::zeroed() };
    let rc = unsafe { ossup_text_to_utf8(buf.as_ptr(), buf.len(), truncated, &mut raw) };
    if rc == 0 && !raw.data.is_null() {
        let s = if raw.len > 0 {
            let slice = unsafe { std::slice::from_raw_parts(raw.data, raw.len) };
            String::from_utf8_lossy(slice).into_owned()
        } else {
            String::new()
        };
        unsafe { ossup_bytes_free(&mut raw) };
        return s;
    }
    String::from_utf8_lossy(buf).into_owned()
}

fn c_arr(buf: &[c_char]) -> String {
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

fn copy_c(dst: &mut [c_char], src: &str) {
    let bytes = src.as_bytes();
    let n = bytes.len().min(dst.len().saturating_sub(1));
    for i in 0..n {
        dst[i] = bytes[i] as c_char;
    }
    if !dst.is_empty() {
        dst[n] = 0;
    }
}

fn format_err(_client: *mut OssupClientRaw, rc: i32) -> String {
    match -rc {
        1 => "参数无效",
        2 => "内存不足",
        3 => "文件读写失败",
        4 => "网络连接失败，请检查网络或地域配置",
        5 => "访问被拒绝，请检查账号凭证或权限",
        6 => "目标文件或路径不存在",
        7 => "数据解析失败",
        8 => "请求范围超出文件大小",
        9 => "路径或内容过长",
        _ => "操作未能完成，请重试",
    }
    .to_string()
}

pub fn default_config_dir() -> Option<std::path::PathBuf> {
    let mut path_buf = [0 as c_char; 1024];
    let rc = unsafe { ossup_cfg_default_path(path_buf.as_mut_ptr(), path_buf.len()) };
    if rc < 0 {
        return None;
    }
    std::path::PathBuf::from(c_arr(&path_buf))
        .parent()
        .map(std::path::Path::to_path_buf)
}

pub fn load_default_config() -> Result<Config, String> {
    let mut path_buf = [0 as c_char; 1024];
    let rc = unsafe { ossup_cfg_default_path(path_buf.as_mut_ptr(), path_buf.len()) };
    if rc < 0 {
        return Err(format_err(std::ptr::null_mut(), rc));
    }
    let mut raw: OssupCfgRaw = unsafe { std::mem::zeroed() };
    let rc = unsafe { ossup_cfg_load(path_buf.as_ptr(), &mut raw) };
    if rc < 0 {
        return Err(format_err(std::ptr::null_mut(), rc));
    }

    let mut accounts = Vec::new();
    if !raw.accounts.is_null() && raw.account_count > 0 {
        let slice = unsafe { std::slice::from_raw_parts(raw.accounts, raw.account_count) };
        for a in slice {
            accounts.push(Account {
                name: c_arr(&a.name),
                access_key_id: c_arr(&a.access_key_id),
                access_key_secret: c_arr(&a.access_key_secret),
                endpoint: c_arr(&a.endpoint),
            });
        }
    }

    let cfg = Config {
        access_key_id: c_arr(&raw.access_key_id),
        access_key_secret: c_arr(&raw.access_key_secret),
        endpoint: c_arr(&raw.endpoint),
        ossutil_path: c_arr(&raw.ossutil_path),
        jobs: raw.jobs,
        parallel: raw.parallel,
        part_size_mb: raw.part_size_mb,
        direct: raw.direct,
        accounts,
    };
    unsafe { ossup_cfg_free(&mut raw) };
    Ok(cfg)
}

pub fn save_login_account(
    name: &str,
    ak: &str,
    sk: &str,
    endpoint: &str,
    direct: bool,
) -> Result<Vec<Account>, String> {
    let mut path_buf = [0 as c_char; 1024];
    let rc = unsafe { ossup_cfg_default_path(path_buf.as_mut_ptr(), path_buf.len()) };
    if rc < 0 {
        return Err(format_err(std::ptr::null_mut(), rc));
    }
    let mut raw: OssupCfgRaw = unsafe { std::mem::zeroed() };
    unsafe { ossup_cfg_init(&mut raw) };
    let _ = unsafe { ossup_cfg_load(path_buf.as_ptr(), &mut raw) };

    copy_c(&mut raw.access_key_id, ak);
    copy_c(&mut raw.access_key_secret, sk);
    copy_c(&mut raw.endpoint, endpoint);
    raw.remember = true;
    raw.direct = direct;

    let mut acct: OssupAccountRaw = unsafe { std::mem::zeroed() };
    copy_c(&mut acct.name, if name.is_empty() { ak } else { name });
    copy_c(&mut acct.access_key_id, ak);
    copy_c(&mut acct.access_key_secret, sk);
    copy_c(&mut acct.endpoint, endpoint);
    let _ = unsafe { ossup_cfg_upsert_account(&mut raw, &acct) };

    let rc = unsafe { ossup_cfg_save(path_buf.as_ptr(), &raw) };
    if rc < 0 {
        unsafe { ossup_cfg_free(&mut raw) };
        return Err(format_err(std::ptr::null_mut(), rc));
    }

    let mut accounts = Vec::new();
    if !raw.accounts.is_null() && raw.account_count > 0 {
        let slice = unsafe { std::slice::from_raw_parts(raw.accounts, raw.account_count) };
        for a in slice {
            accounts.push(Account {
                name: c_arr(&a.name),
                access_key_id: c_arr(&a.access_key_id),
                access_key_secret: c_arr(&a.access_key_secret),
                endpoint: c_arr(&a.endpoint),
            });
        }
    }
    unsafe { ossup_cfg_free(&mut raw) };
    Ok(accounts)
}

/// Probe a small batch of candidate buckets in parallel (2s/4s short timeout),
/// preserving input order so newly loaded buckets append smoothly on scroll.
pub fn probe_bucket_batch(
    ak: &str,
    sk: &str,
    default_endpoint: &str,
    proxy_url: Option<&str>,
    batch: Vec<Bucket>,
) -> Vec<(Bucket, bool)> {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    if batch.is_empty() {
        return Vec::new();
    }
    let flags: Vec<AtomicBool> = (0..batch.len()).map(|_| AtomicBool::new(false)).collect();
    let next = AtomicUsize::new(0);
    let workers = batch.len().min(12);

    std::thread::scope(|s| {
        for _ in 0..workers {
            let batch_ref = &batch;
            let flags_ref = &flags;
            let next_ref = &next;
            s.spawn(move || {
                let Ok(client) = OssClient::new(ak, sk, default_endpoint) else {
                    return;
                };
                client.set_timeout(2, 4);
                if let Some(p) = proxy_url {
                    if !p.is_empty() {
                        let _ = client.set_proxy(p);
                    }
                }
                loop {
                    let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                    if idx >= batch_ref.len() {
                        break;
                    }
                    let b = &batch_ref[idx];
                    let ep = if !b.extranet_endpoint.is_empty() {
                        b.extranet_endpoint.clone()
                    } else if b.location.starts_with("oss-") {
                        format!("{}.aliyuncs.com", b.location)
                    } else {
                        default_endpoint.to_string()
                    };
                    if client.set_endpoint(&ep).is_ok()
                        && client.list_objects(&b.name, "", "", 1).is_ok()
                    {
                        flags_ref[idx].store(true, Ordering::Relaxed);
                    }
                }
            });
        }
    });

    batch
        .into_iter()
        .zip(flags)
        .map(|(b, ok)| (b, ok.into_inner()))
        .collect()
}

pub struct OssClient {
    ptr: *mut OssupClientRaw,
}

unsafe impl Send for OssClient {}

impl Drop for OssClient {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { ossup_client_destroy(self.ptr) };
        }
    }
}

impl OssClient {
    pub fn new(ak: &str, sk: &str, endpoint: &str) -> Result<Self, String> {
        let mut raw: OssupCfgRaw = unsafe { std::mem::zeroed() };
        unsafe { ossup_cfg_init(&mut raw) };
        copy_c(&mut raw.access_key_id, ak);
        copy_c(&mut raw.access_key_secret, sk);
        copy_c(&mut raw.endpoint, endpoint);
        let ptr = unsafe { ossup_client_create(&raw) };
        if ptr.is_null() {
            return Err("无法初始化客户端".into());
        }
        Ok(Self { ptr })
    }

    pub fn set_endpoint(&self, endpoint: &str) -> Result<(), String> {
        let c_ep = CString::new(endpoint).map_err(|_| "无效 endpoint".to_string())?;
        let rc = unsafe { ossup_client_set_endpoint(self.ptr, c_ep.as_ptr()) };
        if rc < 0 {
            return Err(format_err(self.ptr, rc));
        }
        Ok(())
    }

    pub fn set_proxy(&self, proxy_url: &str) -> Result<(), String> {
        let c_proxy = CString::new(proxy_url).map_err(|_| "无效 proxy".to_string())?;
        let rc = unsafe { ossup_client_set_proxy(self.ptr, c_proxy.as_ptr()) };
        if rc < 0 {
            return Err(format_err(self.ptr, rc));
        }
        Ok(())
    }

    pub fn set_timeout(&self, connect_sec: u32, total_sec: u32) {
        let _ = unsafe { ossup_client_set_timeout(self.ptr, connect_sec, total_sec) };
    }

    pub fn list_buckets(&self) -> Result<Vec<Bucket>, String> {
        let mut all = Vec::new();
        let mut marker = String::new();
        for _ in 0..50 {
            let c_marker = if marker.is_empty() {
                None
            } else {
                Some(CString::new(marker.as_str()).map_err(|_| "无效 marker".to_string())?)
            };
            let mut list: OssupBucketListRaw = unsafe { std::mem::zeroed() };
            let rc = unsafe {
                ossup_list_buckets(
                    self.ptr,
                    c_marker.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                    1000,
                    &mut list,
                )
            };
            if rc < 0 {
                return Err(format_err(self.ptr, rc));
            }
            if !list.items.is_null() && list.len > 0 {
                let slice = unsafe { std::slice::from_raw_parts(list.items, list.len) };
                for b in slice {
                    all.push(Bucket {
                        name: c_arr(&b.name),
                        location: c_arr(&b.location),
                        storage_class: c_arr(&b.storage_class),
                        extranet_endpoint: c_arr(&b.extranet_endpoint),
                        creation_date: c_arr(&b.creation_date),
                    });
                }
            }
            let truncated = list.truncated;
            marker = c_arr(&list.next_marker);
            unsafe { ossup_bucket_list_free(&mut list) };
            if !truncated || marker.is_empty() {
                break;
            }
        }
        Ok(all)
    }

    pub fn list_objects(
        &self,
        bucket: &str,
        prefix: &str,
        token: &str,
        max_keys: u32,
    ) -> Result<PageResult, String> {
        let c_bucket = CString::new(bucket).map_err(|_| "无效 bucket".to_string())?;
        let c_prefix = if prefix.is_empty() {
            None
        } else {
            Some(CString::new(prefix).map_err(|_| "无效 prefix".to_string())?)
        };
        let c_token = if token.is_empty() {
            None
        } else {
            Some(CString::new(token).map_err(|_| "无效 token".to_string())?)
        };

        let mut list: OssupObjectListRaw = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            ossup_list_objects(
                self.ptr,
                c_bucket.as_ptr(),
                c_prefix.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                c_token.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                max_keys,
                &mut list,
            )
        };
        if rc < 0 {
            return Err(format_err(self.ptr, rc));
        }

        let mut dirs = Vec::new();
        let mut files = Vec::new();
        if !list.items.is_null() && list.len > 0 {
            let slice = unsafe { std::slice::from_raw_parts(list.items, list.len) };
            for raw in slice {
                let key = if raw.key.is_null() {
                    String::new()
                } else {
                    unsafe { CStr::from_ptr(raw.key) }
                        .to_string_lossy()
                        .into_owned()
                };
                let stripped = key.strip_prefix(prefix).unwrap_or(&key);
                let name = stripped.trim_end_matches('/').to_string();
                if name.is_empty() {
                    continue;
                }
                let item = OssItem {
                    name,
                    key,
                    size: raw.size,
                    modified: c_arr(&raw.modified),
                    storage_class: c_arr(&raw.storage_class),
                    is_dir: raw.is_dir,
                };
                if item.is_dir {
                    dirs.push(item);
                } else {
                    files.push(item);
                }
            }
        }
        dirs.extend(files);

        let next_token = c_arr(&list.next_token);
        let truncated = list.truncated;
        unsafe { ossup_object_list_free(&mut list) };

        Ok(PageResult {
            items: dirs,
            next_token,
            truncated,
        })
    }

    pub fn presign_url(&self, bucket: &str, key: &str, expires_sec: u32) -> Result<String, String> {
        let c_bucket = CString::new(bucket).map_err(|_| "无效 bucket".to_string())?;
        let c_key = CString::new(key).map_err(|_| "无效 key".to_string())?;
        let mut out = [0 as c_char; 4096];
        let rc = unsafe {
            ossup_presign_url(
                self.ptr,
                c_bucket.as_ptr(),
                c_key.as_ptr(),
                expires_sec,
                out.as_mut_ptr(),
                out.len(),
            )
        };
        if rc < 0 {
            return Err(format_err(self.ptr, rc));
        }
        Ok(c_arr(&out))
    }

    pub fn fetch_bytes(
        &self,
        bucket: &str,
        key: &str,
        offset: u64,
        max_bytes: usize,
    ) -> Result<FetchedBytes, String> {
        let c_bucket = CString::new(bucket).map_err(|_| "无效 bucket".to_string())?;
        let c_key = CString::new(key).map_err(|_| "无效 key".to_string())?;
        let mut raw: OssupBytesRaw = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            ossup_fetch_bytes(
                self.ptr,
                c_bucket.as_ptr(),
                c_key.as_ptr(),
                offset,
                max_bytes,
                &mut raw,
            )
        };
        if rc < 0 {
            return Err(format_err(self.ptr, rc));
        }
        let data = if !raw.data.is_null() && raw.len > 0 {
            unsafe { std::slice::from_raw_parts(raw.data, raw.len) }.to_vec()
        } else {
            Vec::new()
        };
        let res = FetchedBytes {
            data,
            total_size: raw.total_size,
            truncated: raw.truncated,
        };
        unsafe { ossup_bytes_free(&mut raw) };
        Ok(res)
    }

    pub fn fetch_processed(
        &self,
        bucket: &str,
        key: &str,
        x_oss_process: &str,
    ) -> Result<Vec<u8>, String> {
        let c_bucket = CString::new(bucket).map_err(|_| "无效 bucket".to_string())?;
        let c_key = CString::new(key).map_err(|_| "无效 key".to_string())?;
        let c_proc = CString::new(x_oss_process).map_err(|_| "无效处理参数".to_string())?;
        let mut raw: OssupBytesRaw = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            ossup_fetch_processed(
                self.ptr,
                c_bucket.as_ptr(),
                c_key.as_ptr(),
                c_proc.as_ptr(),
                &mut raw,
            )
        };
        if rc < 0 {
            return Err(format_err(self.ptr, rc));
        }
        let data = if !raw.data.is_null() && raw.len > 0 {
            unsafe { std::slice::from_raw_parts(raw.data, raw.len) }.to_vec()
        } else {
            Vec::new()
        };
        unsafe { ossup_bytes_free(&mut raw) };
        Ok(data)
    }

    pub fn preview_text(
        &self,
        bucket: &str,
        key: &str,
        offset: u64,
        max_bytes: usize,
    ) -> Result<TextChunk, String> {
        let c_bucket = CString::new(bucket).map_err(|_| "无效 bucket".to_string())?;
        let c_key = CString::new(key).map_err(|_| "无效 key".to_string())?;
        let mut raw: OssupTextChunkRaw = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            ossup_preview_text(
                self.ptr,
                c_bucket.as_ptr(),
                c_key.as_ptr(),
                offset,
                max_bytes,
                &mut raw,
            )
        };
        if rc < 0 {
            return Err(format_err(self.ptr, rc));
        }
        let text = if !raw.data.is_null() && raw.len > 0 {
            let bytes = unsafe { std::slice::from_raw_parts(raw.data as *const u8, raw.len) };
            String::from_utf8_lossy(bytes).into_owned()
        } else {
            String::new()
        };
        let chunk = TextChunk {
            text,
            next_offset: raw.next_offset,
            total_size: raw.total_size,
            eof: raw.eof,
            is_binary: raw.is_binary,
        };
        unsafe { ossup_text_chunk_free(&mut raw) };
        Ok(chunk)
    }

    pub fn zip_open(&self, bucket: &str, key: &str, known_size: u64) -> Result<OssZip, String> {
        let c_bucket = CString::new(bucket).map_err(|_| "无效 bucket".to_string())?;
        let c_key = CString::new(key).map_err(|_| "无效 key".to_string())?;
        let mut ptr: *mut OssupZipRaw = std::ptr::null_mut();
        let rc = unsafe {
            ossup_zip_open(
                self.ptr,
                c_bucket.as_ptr(),
                c_key.as_ptr(),
                known_size,
                &mut ptr,
            )
        };
        if rc < 0 || ptr.is_null() {
            return Err(format_err(self.ptr, rc));
        }
        Ok(OssZip { ptr })
    }

    pub fn zip_read_entry(
        &self,
        zip: &OssZip,
        idx: usize,
        max_bytes: usize,
    ) -> Result<FetchedBytes, String> {
        let mut raw: OssupBytesRaw = unsafe { std::mem::zeroed() };
        let rc = unsafe { ossup_zip_read_entry(self.ptr, zip.ptr, idx, max_bytes, &mut raw) };
        if rc < 0 {
            return Err(format_err(self.ptr, rc));
        }
        let data = if !raw.data.is_null() && raw.len > 0 {
            unsafe { std::slice::from_raw_parts(raw.data, raw.len) }.to_vec()
        } else {
            Vec::new()
        };
        let res = FetchedBytes {
            data,
            total_size: raw.total_size,
            truncated: raw.truncated,
        };
        unsafe { ossup_bytes_free(&mut raw) };
        Ok(res)
    }
}

pub struct DirectTunnel {
    ptr: *mut OssupDirectTunnelRaw,
}

unsafe impl Send for DirectTunnel {}
unsafe impl Sync for DirectTunnel {}

impl Drop for DirectTunnel {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { ossup_direct_stop(self.ptr) };
        }
    }
}

impl DirectTunnel {
    pub fn start() -> Result<Self, String> {
        let mut ptr: *mut OssupDirectTunnelRaw = std::ptr::null_mut();
        let rc = unsafe { ossup_direct_start(&mut ptr) };
        if rc < 0 || ptr.is_null() {
            return Err(format_err(std::ptr::null_mut(), rc));
        }
        Ok(Self { ptr })
    }

    pub fn proxy_url(&self) -> String {
        unsafe { CStr::from_ptr(ossup_direct_proxy_url(self.ptr)) }
            .to_string_lossy()
            .into_owned()
    }
}

pub struct StreamProxy {
    ptr: *mut OssupStreamProxyRaw,
}

unsafe impl Send for StreamProxy {}
unsafe impl Sync for StreamProxy {}

impl Drop for StreamProxy {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { ossup_stream_proxy_stop(self.ptr) };
        }
    }
}

impl StreamProxy {
    pub fn start(
        ak: &str,
        sk: &str,
        endpoint: &str,
        upstream_proxy: Option<&str>,
    ) -> Result<Self, String> {
        let mut raw: OssupCfgRaw = unsafe { std::mem::zeroed() };
        unsafe { ossup_cfg_init(&mut raw) };
        copy_c(&mut raw.access_key_id, ak);
        copy_c(&mut raw.access_key_secret, sk);
        copy_c(&mut raw.endpoint, endpoint);

        let c_proxy = match upstream_proxy {
            Some(p) if !p.is_empty() => {
                Some(CString::new(p).map_err(|_| "无效 proxy".to_string())?)
            }
            _ => None,
        };
        let mut ptr: *mut OssupStreamProxyRaw = std::ptr::null_mut();
        let rc = unsafe {
            ossup_stream_proxy_start(
                &raw,
                c_proxy.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                &mut ptr,
            )
        };
        if rc < 0 || ptr.is_null() {
            return Err(format_err(std::ptr::null_mut(), rc));
        }
        Ok(Self { ptr })
    }

    pub fn set_endpoint(&self, endpoint: &str) -> Result<(), String> {
        let c_ep = CString::new(endpoint).map_err(|_| "无效 endpoint".to_string())?;
        let rc = unsafe { ossup_stream_proxy_set_endpoint(self.ptr, c_ep.as_ptr()) };
        if rc < 0 {
            return Err(format_err(std::ptr::null_mut(), rc));
        }
        Ok(())
    }

    pub fn register(&self, bucket: &str, key: &str, known_size: u64) -> Result<String, String> {
        let c_bucket = CString::new(bucket).map_err(|_| "无效 bucket".to_string())?;
        let c_key = CString::new(key).map_err(|_| "无效 key".to_string())?;
        let mut out = [0 as c_char; 512];
        let rc = unsafe {
            ossup_stream_proxy_register(
                self.ptr,
                c_bucket.as_ptr(),
                c_key.as_ptr(),
                known_size,
                out.as_mut_ptr(),
                out.len(),
            )
        };
        if rc < 0 {
            return Err(format_err(std::ptr::null_mut(), rc));
        }
        Ok(c_arr(&out))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MediaState {
    pub time_pos: f64,
    pub duration: f64,
    pub volume: f64,
    pub video_w: u32,
    pub video_h: u32,
    pub paused: bool,
    pub eof: bool,
    pub has_video: bool,
    pub frame_ready: bool,
}

pub fn media_available() -> bool {
    unsafe { ossup_media_available() }
}

pub struct MediaPlayer {
    ptr: *mut OssupMediaRaw,
}

unsafe impl Send for MediaPlayer {}

impl Drop for MediaPlayer {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { ossup_media_destroy(self.ptr) };
        }
    }
}

impl MediaPlayer {
    pub fn new(audio_only: bool) -> Result<Self, String> {
        let mut ptr: *mut OssupMediaRaw = std::ptr::null_mut();
        let rc = unsafe { ossup_media_create(audio_only, &mut ptr) };
        if rc < 0 || ptr.is_null() {
            return Err(format_err(std::ptr::null_mut(), rc));
        }
        Ok(Self { ptr })
    }

    pub fn open(&self, url: &str) -> Result<(), String> {
        let c_url = CString::new(url).map_err(|_| "无效媒体 URL".to_string())?;
        let rc = unsafe { ossup_media_open(self.ptr, c_url.as_ptr()) };
        if rc < 0 {
            return Err(format_err(std::ptr::null_mut(), rc));
        }
        Ok(())
    }

    pub fn set_pause(&self, paused: bool) {
        let _ = unsafe { ossup_media_set_pause(self.ptr, paused) };
    }

    pub fn seek(&self, seconds: f64) {
        let _ = unsafe { ossup_media_seek(self.ptr, seconds) };
    }

    pub fn set_volume(&self, vol: f64) {
        let _ = unsafe { ossup_media_set_volume(self.ptr, vol) };
    }

    pub fn poll(&self) -> MediaState {
        let mut raw: OssupMediaStateRaw = unsafe { std::mem::zeroed() };
        if unsafe { ossup_media_poll(self.ptr, &mut raw) } < 0 {
            return MediaState::default();
        }
        MediaState {
            time_pos: raw.time_pos,
            duration: raw.duration,
            volume: raw.volume,
            video_w: raw.video_w,
            video_h: raw.video_h,
            paused: raw.paused,
            eof: raw.eof,
            has_video: raw.has_video,
            frame_ready: raw.frame_ready,
        }
    }

    pub fn render_bgra(&self, w: u32, h: u32, buf: &mut [u8]) -> bool {
        unsafe { ossup_media_render_bgra(self.ptr, w, h, buf.as_mut_ptr(), buf.len()) == 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferState {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct TransferStatus {
    pub state: TransferState,
    pub percent: f64,
    pub speed: String,
}

pub struct TransferTask {
    ptr: *mut OssupTransferRaw,
}

unsafe impl Send for TransferTask {}

impl Drop for TransferTask {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { ossup_transfer_destroy(self.ptr) };
        }
    }
}

impl TransferTask {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        ak: &str,
        sk: &str,
        endpoint: &str,
        ossutil_path: &str,
        proxy_url: Option<&str>,
        source: &str,
        target: &str,
        jobs: u32,
        parallel: u32,
        part_size_mb: u32,
        recursive: bool,
    ) -> Result<Self, String> {
        let mut raw_cfg: OssupCfgRaw = unsafe { std::mem::zeroed() };
        unsafe { ossup_cfg_init(&mut raw_cfg) };
        copy_c(&mut raw_cfg.access_key_id, ak);
        copy_c(&mut raw_cfg.access_key_secret, sk);
        copy_c(&mut raw_cfg.endpoint, endpoint);

        let c_src = CString::new(source).map_err(|_| "无效源路径".to_string())?;
        let c_dst = CString::new(target).map_err(|_| "无效目标路径".to_string())?;
        let c_bin = if ossutil_path.is_empty() {
            None
        } else {
            Some(CString::new(ossutil_path).map_err(|_| "无效 ossutil 路径".to_string())?)
        };
        let c_proxy = match proxy_url {
            Some(p) if !p.is_empty() => {
                Some(CString::new(p).map_err(|_| "无效代理地址".to_string())?)
            }
            _ => None,
        };

        let req = OssupTransferReqRaw {
            source: c_src.as_ptr(),
            target: c_dst.as_ptr(),
            ossutil_path: c_bin.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            proxy_url: c_proxy.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            jobs,
            parallel,
            part_size_mb,
            recursive,
        };

        let mut ptr: *mut OssupTransferRaw = std::ptr::null_mut();
        let rc = unsafe { ossup_transfer_start(&raw_cfg, &req, &mut ptr) };
        if rc < 0 || ptr.is_null() {
            return Err(format_err(std::ptr::null_mut(), rc));
        }
        Ok(Self { ptr })
    }

    pub fn poll(&self) -> TransferStatus {
        let mut raw: OssupTransferStatusRaw = unsafe { std::mem::zeroed() };
        let _ = unsafe { ossup_transfer_poll(self.ptr, &mut raw) };
        let state = match raw.state {
            0 => TransferState::Running,
            1 => TransferState::Done,
            3 => TransferState::Cancelled,
            _ => TransferState::Failed,
        };
        TransferStatus {
            state,
            percent: raw.percent,
            speed: c_arr(&raw.speed),
        }
    }

    pub fn cancel(&self) {
        let _ = unsafe { ossup_transfer_cancel(self.ptr) };
    }
}

pub fn ossutil_mkdir(
    ak: &str,
    sk: &str,
    endpoint: &str,
    ossutil_path: &str,
    proxy_url: Option<&str>,
    oss_uri: &str,
) -> Result<(), String> {
    let mut raw_cfg: OssupCfgRaw = unsafe { std::mem::zeroed() };
    unsafe { ossup_cfg_init(&mut raw_cfg) };
    copy_c(&mut raw_cfg.access_key_id, ak);
    copy_c(&mut raw_cfg.access_key_secret, sk);
    copy_c(&mut raw_cfg.endpoint, endpoint);

    let c_uri = CString::new(oss_uri).map_err(|_| "无效 OSS 路径".to_string())?;
    let c_bin = if ossutil_path.is_empty() {
        None
    } else {
        Some(CString::new(ossutil_path).map_err(|_| "无效 ossutil 路径".to_string())?)
    };
    let c_proxy = match proxy_url {
        Some(p) if !p.is_empty() => {
            Some(CString::new(p).map_err(|_| "无效代理地址".to_string())?)
        }
        _ => None,
    };
    let mut err_buf = [0 as c_char; 256];
    let rc = unsafe {
        ossup_ossutil_mkdir(
            &raw_cfg,
            c_bin.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            c_proxy.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            c_uri.as_ptr(),
            err_buf.as_mut_ptr(),
            err_buf.len(),
        )
    };
    if rc < 0 {
        let detail = c_arr(&err_buf);
        return Err(if detail.is_empty() {
            format_err(std::ptr::null_mut(), rc)
        } else {
            detail
        });
    }
    Ok(())
}

pub fn ossutil_rm(
    ak: &str,
    sk: &str,
    endpoint: &str,
    ossutil_path: &str,
    proxy_url: Option<&str>,
    oss_uri: &str,
    recursive: bool,
) -> Result<(), String> {
    let mut raw_cfg: OssupCfgRaw = unsafe { std::mem::zeroed() };
    unsafe { ossup_cfg_init(&mut raw_cfg) };
    copy_c(&mut raw_cfg.access_key_id, ak);
    copy_c(&mut raw_cfg.access_key_secret, sk);
    copy_c(&mut raw_cfg.endpoint, endpoint);

    let c_uri = CString::new(oss_uri).map_err(|_| "无效 OSS 路径".to_string())?;
    let c_bin = if ossutil_path.is_empty() {
        None
    } else {
        Some(CString::new(ossutil_path).map_err(|_| "无效 ossutil 路径".to_string())?)
    };
    let c_proxy = match proxy_url {
        Some(p) if !p.is_empty() => {
            Some(CString::new(p).map_err(|_| "无效代理地址".to_string())?)
        }
        _ => None,
    };
    let mut err_buf = [0 as c_char; 256];
    let rc = unsafe {
        ossup_ossutil_rm(
            &raw_cfg,
            c_bin.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            c_proxy.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            c_uri.as_ptr(),
            recursive,
            err_buf.as_mut_ptr(),
            err_buf.len(),
        )
    };
    if rc < 0 {
        let detail = c_arr(&err_buf);
        return Err(if detail.is_empty() {
            format_err(std::ptr::null_mut(), rc)
        } else {
            detail
        });
    }
    Ok(())
}
