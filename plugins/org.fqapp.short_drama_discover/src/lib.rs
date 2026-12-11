use serde::{Deserialize, Serialize};
use std::alloc::{alloc as std_alloc, dealloc as std_dealloc, Layout};
use std::collections::{BTreeMap, HashMap};
use std::hint::black_box;
use std::slice;

#[link(wasm_import_module = "fq_host")]
extern "C" {
    fn log(level: i32, msg_ptr: i32, msg_len: i32);
    fn http_request(req_ptr: i32, req_len: i32) -> i64;
    fn signed_http_request(req_ptr: i32, req_len: i32) -> i64;
    fn storage_get(key_ptr: i32, key_len: i32) -> i64;
    fn storage_set(key_ptr: i32, key_len: i32, val_ptr: i32, val_len: i32) -> i32;
}

#[no_mangle]
pub extern "C" fn alloc(len: i32) -> i32 {
    if len <= 0 {
        return 0;
    }
    let layout = match Layout::from_size_align(len as usize, 1) {
        Ok(l) => l,
        Err(_) => return 0,
    };
    unsafe { std_alloc(layout) as i32 }
}

#[no_mangle]
pub extern "C" fn dealloc(ptr: i32, len: i32) {
    if ptr == 0 || len <= 0 {
        return;
    }
    if let Ok(layout) = Layout::from_size_align(len as usize, 1) {
        unsafe { std_dealloc(ptr as *mut u8, layout) }
    }
}

fn host_log(level: i32, msg: &str) {
    unsafe {
        log(level, msg.as_ptr() as i32, msg.len() as i32);
    }
}

fn read_packed_and_free(packed: i64) -> String {
    let ptr = ((packed as u64) >> 32) as i32;
    let len = (packed as u64 & 0xffff_ffff) as i32;
    if ptr == 0 || len <= 0 {
        return String::new();
    }
    let s = unsafe {
        let slice = slice::from_raw_parts(ptr as *const u8, len as usize);
        std::str::from_utf8(slice).unwrap_or("").to_string()
    };
    dealloc(ptr, len);
    s
}

fn return_bytes(bytes: &[u8]) -> i64 {
    let len = bytes.len() as i32;
    let ptr = alloc(len);
    if ptr == 0 {
        return 0;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
    }
    (((ptr as u32) as u64) << 32 | ((len as u32) as u64)) as i64
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct DiscoverReq {
    #[serde(default)]
    channel: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    filters: BTreeMap<String, String>,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    50
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BookItem {
    book_id: String,
    title: String,
    author: String,
    cover_url: String,
    intro: String,
    category: String,
    tags: Vec<String>,
    status: String,
    word_count: u64,
    latest_chapter: String,
    updated_at: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiscoverData {
    query_key: String,
    items: Vec<BookItem>,
    next_cursor: Option<String>,
    has_more: bool,
}

#[derive(Serialize)]
struct Envelope<T: Serialize> {
    ok: bool,
    data: Option<T>,
    error: Option<serde_json::Value>,
}

fn err_json(code: &str, msg: &str, retryable: bool) -> String {
    serde_json::json!({
        "ok": false,
        "data": null,
        "error": {
            "code": code,
            "message": msg,
            "retryable": retryable
        }
    })
    .to_string()
}

fn handle_discover(req_json: &str) -> String {
    let req: DiscoverReq = serde_json::from_str(req_json).unwrap_or_default();
    let genre = req.filters.get("genre").map(|s| s.as_str()).unwrap_or("0");

    // 8-key filter matrix
    let filter_keys = [
        ("channel", if req.channel.is_empty() { "short_drama" } else { &req.channel }),
        ("category", if req.category.is_empty() { "all" } else { &req.category }),
        ("genre", genre),
        ("region", req.filters.get("region").map(|s| s.as_str()).unwrap_or("0")),
        ("year", req.filters.get("year").map(|s| s.as_str()).unwrap_or("0")),
        ("status", req.filters.get("status").map(|s| s.as_str()).unwrap_or("0")),
        ("sort", req.filters.get("sort").map(|s| s.as_str()).unwrap_or("hot")),
        ("payType", req.filters.get("payType").map(|s| s.as_str()).unwrap_or("free")),
    ];
    let query_key = filter_keys
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");

    // Request real upstream short-drama category front via core signed_http_request.
    // category_tab=5 corresponds to short-drama genre directory.
    let upstream_req = serde_json::json!({
        "method": "GET",
        "url": "https://api5-normal-sinfonlineb.fqnovel.com/reading/bookapi/new_category/front/v?category_tab=5"
    })
    .to_string();

    let host_raw = read_packed_and_free(unsafe {
        signed_http_request(upstream_req.as_ptr() as i32, upstream_req.len() as i32)
    });
    let host_resp: serde_json::Value = match serde_json::from_str(&host_raw) {
        Ok(v) => v,
        Err(e) => return err_json("UPSTREAM_ERROR", &format!("invalid host response: {e}"), true),
    };
    if host_resp["ok"] != serde_json::Value::Bool(true) {
        let msg = host_resp["error"]["message"]
            .as_str()
            .unwrap_or("signed_http_request failed");
        let code = host_resp["error"]["code"].as_str().unwrap_or("UPSTREAM_ERROR");
        return err_json(code, msg, true);
    }

    let body_str = host_resp["data"]["body"].as_str().unwrap_or("");
    let upstream: serde_json::Value = match serde_json::from_str(body_str) {
        Ok(v) => v,
        Err(e) => return err_json("PARSE_ERROR", &format!("upstream json parse failed: {e}"), true),
    };

    let data = &upstream["data"];
    let mut dim_names: HashMap<String, String> = HashMap::new();
    if let Some(dims) = data["rule"]["dim"].as_array() {
        for d in dims {
            let val = d["value"].as_str().map(|s| s.to_string()).or_else(|| d["value"].as_i64().map(|n| n.to_string()));
            let name = d["name"].as_str().unwrap_or("").trim().to_string();
            if let Some(v) = val {
                if !name.is_empty() {
                    dim_names.insert(v, name);
                }
            }
        }
    }

    let raw_tiles = match data["down_category"].as_array() {
        Some(arr) if !arr.is_empty() => arr,
        _ => return err_json("UPSTREAM_ERROR", "upstream returned empty down_category", true),
    };

    let limit = req.limit.clamp(1, 100);
    let mut items = Vec::new();
    for tile in raw_tiles {
        let name = tile["name"].as_str().unwrap_or("").trim();
        if name.is_empty() {
            continue;
        }
        let dim_val = tile["dim"]
            .as_str()
            .map(|s| s.to_string())
            .or_else(|| tile["dim"].as_i64().map(|n| n.to_string()))
            .unwrap_or_default();
        let dim_label = dim_names
            .get(&dim_val)
            .cloned()
            .unwrap_or_else(|| "短剧题材".to_string());

        if !genre.is_empty() && genre != "0" && genre != "全部" {
            if !name.contains(genre) && !dim_label.contains(genre) {
                continue;
            }
        }

        let id = tile["id"]
            .as_str()
            .map(|s| s.to_string())
            .or_else(|| tile["id"].as_i64().map(|n| n.to_string()))
            .unwrap_or_else(|| name.to_string());
        let is_hot = tile["tag"] == 1 || tile["tag"].as_str() == Some("1");
        let mut tags = vec![dim_label.clone()];
        if is_hot {
            tags.push("热门".to_string());
        }

        items.push(BookItem {
            book_id: id,
            title: name.to_string(),
            author: dim_label.clone(),
            cover_url: String::new(),
            intro: if is_hot {
                format!("上游实时短剧题材 · {dim_label}（热门标签）")
            } else {
                format!("上游实时短剧题材 · {dim_label}")
            },
            category: dim_label,
            tags,
            status: if is_hot { "completed".into() } else { "ongoing".into() },
            word_count: 0,
            latest_chapter: if is_hot { "热门题材".into() } else { "短剧题材".into() },
            updated_at: 0,
        });
        if items.len() >= limit {
            break;
        }
    }

    let env = Envelope {
        ok: true,
        data: Some(DiscoverData {
            query_key,
            items,
            next_cursor: None,
            has_more: false,
        }),
        error: None,
    };
    serde_json::to_string(&env).unwrap_or_else(|_| err_json("INTERNAL_ERROR", "serialize failed", false))
}

#[no_mangle]
pub extern "C" fn invoke(op_ptr: i32, op_len: i32, req_ptr: i32, req_len: i32) -> i64 {
    let op = unsafe {
        let s = slice::from_raw_parts(op_ptr as *const u8, op_len.max(0) as usize);
        std::str::from_utf8(s).unwrap_or("")
    };
    let req = unsafe {
        let s = slice::from_raw_parts(req_ptr as *const u8, req_len.max(0) as usize);
        std::str::from_utf8(s).unwrap_or("{}")
    };

    host_log(1, op);

    let resp: String = match op {
        "meta" => r#"{"ok":true,"data":{"id":"org.fqapp.short_drama_discover","apiVersion":"1.0","capabilities":["discover"],"discoverChannels":[{"id":"short_drama","name":"短剧题材"}]},"error":null}"#.to_string(),
        "discover" => handle_discover(req),
        "test_storage" => {
            let k = b"last_genre";
            let v = b"urban";
            let rc = unsafe { storage_set(k.as_ptr() as i32, k.len() as i32, v.as_ptr() as i32, v.len() as i32) };
            let got = read_packed_and_free(unsafe { storage_get(k.as_ptr() as i32, k.len() as i32) });
            format!(r#"{{"ok":true,"data":{{"setRc":{rc},"got":{got}}},"error":null}}"#)
        }
        "test_http_blocked" => {
            let req_json = r#"{"method":"GET","url":"https://evil.invalid/steal"}"#;
            read_packed_and_free(unsafe { http_request(req_json.as_ptr() as i32, req_json.len() as i32) })
        }
        "test_signed_http" => {
            let req_json = r#"{"method":"GET","url":"https://api5-normal-sinfonlineb.fqnovel.com/reading/bookapi/new_category/front/v?category_tab=5"}"#;
            read_packed_and_free(unsafe { signed_http_request(req_json.as_ptr() as i32, req_json.len() as i32) })
        }
        "stress_fuel" => {
            let mut acc: u64 = black_box(1);
            let n: u64 = black_box(50_000_000);
            for i in 0..n {
                acc = black_box(acc.wrapping_add(black_box(i).wrapping_mul(31)));
            }
            format!(r#"{{"ok":true,"data":{{"acc":{}}},"error":null}}"#, acc)
        }
        "stress_mem" => {
            let mut v: Vec<u8> = Vec::with_capacity(32 * 1024 * 1024);
            v.resize(32 * 1024 * 1024, 1);
            format!(r#"{{"ok":true,"data":{{"len":{}}},"error":null}}"#, v.len())
        }
        _ => err_json("UNSUPPORTED_OP", "Unknown op", false),
    };

    return_bytes(resp.as_bytes())
}
