use serde::Serialize;
use std::alloc::{alloc as std_alloc, dealloc as std_dealloc, Layout};
use std::slice;

#[link(wasm_import_module = "fq_host")]
extern "C" {
    fn log(level: i32, msg_ptr: i32, msg_len: i32);
    fn signed_http_request(req_ptr: i32, req_len: i32) -> i64;
}

#[no_mangle]
pub extern "C" fn alloc(len: i32) -> i32 {
    if len <= 0 {
        return 0;
    }
    Layout::from_size_align(len as usize, 1)
        .ok()
        .map(|l| unsafe { std_alloc(l) as i32 })
        .unwrap_or(0)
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

fn read_packed_and_free(packed: i64) -> String {
    let ptr = ((packed as u64) >> 32) as i32;
    let len = (packed as u64 & 0xffff_ffff) as i32;
    if ptr == 0 || len <= 0 {
        return String::new();
    }
    let s = unsafe {
        let sl = slice::from_raw_parts(ptr as *const u8, len as usize);
        std::str::from_utf8(sl).unwrap_or("").to_string()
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

fn signed_get_json(url: &str) -> Result<serde_json::Value, String> {
    let req = serde_json::json!({ "method": "GET", "url": url }).to_string();
    let raw = read_packed_and_free(unsafe {
        signed_http_request(req.as_ptr() as i32, req.len() as i32)
    });
    let host_resp: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("invalid host response: {e}"))?;
    if host_resp["ok"] != serde_json::Value::Bool(true) {
        return Err(host_resp["error"]["message"]
            .as_str()
            .unwrap_or("signed_http_request failed")
            .to_string());
    }
    let body = host_resp["data"]["body"].as_str().unwrap_or("");
    serde_json::from_str(body).map_err(|e| format!("upstream json parse failed: {e}"))
}

fn val_str(v: &serde_json::Value) -> String {
    if let Some(s) = v.as_str() {
        s.trim().to_string()
    } else if let Some(n) = v.as_i64() {
        n.to_string()
    } else if let Some(n) = v.as_u64() {
        n.to_string()
    } else {
        String::new()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AudioItem {
    book_id: String,
    title: String,
    author: String,
    category: String,
    intro: String,
    latest_chapter: String,
    status: String,
    tags: Vec<String>,
}

fn collect_items(v: &serde_json::Value, out: &mut Vec<AudioItem>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    match v {
        serde_json::Value::Object(map) => {
            let book_id = val_str(map.get("book_id").unwrap_or(&serde_json::Value::Null));
            let title = val_str(
                map.get("book_name")
                    .or_else(|| map.get("title"))
                    .unwrap_or(&serde_json::Value::Null),
            );
            if !book_id.is_empty() && !title.is_empty() && !out.iter().any(|b| b.book_id == book_id)
            {
                out.push(AudioItem {
                    book_id,
                    title,
                    author: val_str(map.get("author").unwrap_or(&serde_json::Value::Null)),
                    category: "听书".to_string(),
                    intro: val_str(map.get("abstract").unwrap_or(&serde_json::Value::Null)),
                    latest_chapter: val_str(
                        map.get("last_chapter_title")
                            .unwrap_or(&serde_json::Value::Null),
                    ),
                    status: "ongoing".to_string(),
                    tags: vec!["听书".to_string()],
                });
            }
            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                collect_items(child, out, limit);
            }
        }
        serde_json::Value::Array(arr) => {
            for child in arr {
                if out.len() >= limit {
                    break;
                }
                collect_items(child, out, limit);
            }
        }
        _ => {}
    }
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
    unsafe { log(1, op.as_ptr() as i32, op.len() as i32) };

    let resp = match op {
        "meta" => r#"{"ok":true,"data":{"id":"org.fqapp.audio_official","apiVersion":"1.0","capabilities":["home","audio","detail","chapters"]},"error":null}"#.to_string(),
        "home" => {
            let url = "https://api5-normal-sinfonlineb.fqnovel.com/reading/bookapi/homepage/v?tab_type=5&offset=0";
            match signed_get_json(url) {
                Ok(upstream) => {
                    let mut items = Vec::new();
                    collect_items(&upstream["data"], &mut items, 20);
                    serde_json::json!({"ok": true, "data": {"channel": "audio", "items": items}, "error": null}).to_string()
                }
                Err(e) => serde_json::json!({"ok": false, "data": null, "error": {"code": "UPSTREAM_ERROR", "message": e, "retryable": true}}).to_string(),
            }
        }
        "detail" => {
            let v: serde_json::Value = serde_json::from_str(req).unwrap_or_default();
            let id = val_str(&v["bookId"]);
            let url = format!("https://api5-normal-sinfonlineb.fqnovel.com/reading/bookapi/detail/v?book_id={id}");
            match signed_get_json(&url) {
                Ok(upstream) => {
                    let d = &upstream["data"];
                    serde_json::json!({"ok": true, "data": {"bookId": id, "title": val_str(&d["book_name"]), "author": val_str(&d["author"]), "intro": val_str(&d["abstract"]), "category": "听书", "status": "ongoing", "tags": ["听书"]}, "error": null}).to_string()
                }
                Err(e) => serde_json::json!({"ok": false, "data": null, "error": {"code": "UPSTREAM_ERROR", "message": e, "retryable": true}}).to_string(),
            }
        }
        "chapters" => {
            let v: serde_json::Value = serde_json::from_str(req).unwrap_or_default();
            let id = val_str(&v["bookId"]);
            let url = format!("https://api5-normal-sinfonlineb.fqnovel.com/reading/bookapi/directory/all_items/v?book_id={id}");
            match signed_get_json(&url) {
                Ok(upstream) => {
                    let mut chapters = Vec::new();
                    if let Some(list) = upstream["data"]["item_data_list"].as_array() {
                        for (idx, ch) in list.iter().enumerate() {
                            chapters.push(serde_json::json!({"chapterId": val_str(&ch["item_id"]), "title": val_str(&ch["title"]), "index": idx}));
                        }
                    }
                    serde_json::json!({"ok": true, "data": {"bookId": id, "chapters": chapters}, "error": null}).to_string()
                }
                Err(e) => serde_json::json!({"ok": false, "data": null, "error": {"code": "UPSTREAM_ERROR", "message": e, "retryable": true}}).to_string(),
            }
        }
        _ => r#"{"ok":false,"data":null,"error":{"code":"UNSUPPORTED_OP","message":"Unknown op","retryable":false}}"#.to_string(),
    };
    return_bytes(resp.as_bytes())
}
