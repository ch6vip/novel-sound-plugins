use serde::{Deserialize, Serialize};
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

fn url_encode(input: &str) -> String {
    let mut out = String::new();
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn err_json(code: &str, msg: &str, retryable: bool) -> String {
    serde_json::json!({
        "ok": false,
        "data": null,
        "error": { "code": code, "message": msg, "retryable": retryable }
    })
    .to_string()
}

fn signed_get_json(url: &str) -> Result<serde_json::Value, String> {
    let req = serde_json::json!({ "method": "GET", "url": url }).to_string();
    let raw = read_packed_and_free(unsafe {
        signed_http_request(req.as_ptr() as i32, req.len() as i32)
    });
    let host_resp: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("invalid host response: {e}"))?;
    if host_resp["ok"] != serde_json::Value::Bool(true) {
        let msg = host_resp["error"]["message"]
            .as_str()
            .unwrap_or("signed_http_request failed");
        return Err(msg.to_string());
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

fn val_u64(v: &serde_json::Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
        .unwrap_or(0)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SearchReq {
    #[serde(default)]
    query: String,
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    10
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

fn collect_books_from_search(v: &serde_json::Value, out: &mut Vec<BookItem>, limit: usize) {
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
            if !book_id.is_empty() && !title.is_empty() {
                if !out.iter().any(|b| b.book_id == book_id) {
                    let status_raw = val_str(map.get("creation_status").unwrap_or(&serde_json::Value::Null));
                    out.push(BookItem {
                        book_id,
                        title,
                        author: val_str(map.get("author").unwrap_or(&serde_json::Value::Null)),
                        cover_url: val_str(
                            map.get("thumb_url")
                                .or_else(|| map.get("cover_url"))
                                .unwrap_or(&serde_json::Value::Null),
                        ),
                        intro: val_str(
                            map.get("abstract")
                                .or_else(|| map.get("intro"))
                                .unwrap_or(&serde_json::Value::Null),
                        ),
                        category: val_str(map.get("category").unwrap_or(&serde_json::Value::Null)),
                        tags: Vec::new(),
                        status: if status_raw == "0" { "completed".into() } else { "ongoing".into() },
                        word_count: val_u64(map.get("word_number").unwrap_or(&serde_json::Value::Null)),
                        latest_chapter: val_str(
                            map.get("last_chapter_title").unwrap_or(&serde_json::Value::Null),
                        ),
                        updated_at: 0,
                    });
                }
            }
            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                collect_books_from_search(child, out, limit);
            }
        }
        serde_json::Value::Array(arr) => {
            for child in arr {
                if out.len() >= limit {
                    break;
                }
                collect_books_from_search(child, out, limit);
            }
        }
        _ => {}
    }
}

fn handle_search(req_json: &str) -> String {
    let req: SearchReq = serde_json::from_str(req_json).unwrap_or_default();
    let q = req.query.trim();
    if q.is_empty() {
        return err_json("INVALID_ARGUMENT", "query must not be empty", false);
    }
    let offset = req.cursor.as_deref().and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
    let count = req.limit.clamp(1, 30);
    let url = format!(
        "https://api5-normal-sinfonlineb.fqnovel.com/reading/bookapi/search/tab/v?query={}&offset={offset}&count={count}",
        url_encode(q)
    );
    let upstream = match signed_get_json(&url) {
        Ok(v) => v,
        Err(e) => return err_json("UPSTREAM_ERROR", &e, true),
    };
    let mut items = Vec::new();
    collect_books_from_search(&upstream["data"], &mut items, count);
    let next_cursor = if items.len() >= count {
        Some((offset + count).to_string())
    } else {
        None
    };
    serde_json::json!({
        "ok": true,
        "data": {
            "items": items,
            "nextCursor": next_cursor,
            "hasMore": next_cursor.is_some(),
            "total": items.len()
        },
        "error": null
    })
    .to_string()
}

fn handle_detail(req_json: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(req_json).unwrap_or_default();
    let book_id = val_str(&v["bookId"]);
    if book_id.is_empty() {
        return err_json("INVALID_ARGUMENT", "bookId is required", false);
    }
    let url = format!(
        "https://api5-normal-sinfonlineb.fqnovel.com/reading/bookapi/detail/v?book_id={}",
        url_encode(&book_id)
    );
    let upstream = match signed_get_json(&url) {
        Ok(v) => v,
        Err(e) => return err_json("UPSTREAM_ERROR", &e, true),
    };
    let d = if upstream["data"].is_object() {
        &upstream["data"]
    } else {
        &upstream
    };
    let title = val_str(&d["book_name"]);
    if title.is_empty() {
        return err_json("NOT_FOUND", "book detail not found", false);
    }
    let status_raw = val_str(&d["creation_status"]);
    serde_json::json!({
        "ok": true,
        "data": {
            "bookId": book_id,
            "title": title,
            "author": val_str(&d["author"]),
            "coverUrl": val_str(&d["thumb_url"]),
            "intro": val_str(&d["abstract"]),
            "category": val_str(&d["category"]),
            "tags": [],
            "status": if status_raw == "0" { "completed" } else { "ongoing" },
            "wordCount": val_u64(&d["word_number"]),
            "chapterCount": val_u64(&d["serial_count"]),
            "latestChapter": val_str(&d["last_chapter_title"]),
            "updatedAt": 0,
            "extra": {}
        },
        "error": null
    })
    .to_string()
}

fn handle_chapters(req_json: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(req_json).unwrap_or_default();
    let book_id = val_str(&v["bookId"]);
    if book_id.is_empty() {
        return err_json("INVALID_ARGUMENT", "bookId is required", false);
    }
    let url = format!(
        "https://api5-normal-sinfonlineb.fqnovel.com/reading/bookapi/directory/all_items/v?book_id={}",
        url_encode(&book_id)
    );
    let upstream = match signed_get_json(&url) {
        Ok(v) => v,
        Err(e) => return err_json("UPSTREAM_ERROR", &e, true),
    };
    let d = &upstream["data"];
    let mut chapters = Vec::new();
    let mut idx = 0usize;

    if let Some(volumes) = d["chapterListWithVolume"].as_array() {
        for vol in volumes {
            if let Some(arr) = vol.as_array() {
                for ch in arr {
                    let cid = val_str(&ch["itemId"]);
                    let title = val_str(&ch["title"]);
                    if !cid.is_empty() && !title.is_empty() {
                        chapters.push(serde_json::json!({
                            "chapterId": cid,
                            "title": title,
                            "index": idx,
                            "volume": val_str(&ch["volume_name"]),
                            "wordCount": val_u64(&ch["chapter_word_number"]),
                            "isVip": false,
                            "updatedAt": 0
                        }));
                        idx += 1;
                    }
                }
            }
        }
    } else if let Some(list) = d["item_data_list"].as_array() {
        for ch in list {
            let cid = val_str(&ch["item_id"]);
            let title = val_str(&ch["title"]);
            if !cid.is_empty() && !title.is_empty() {
                chapters.push(serde_json::json!({
                    "chapterId": cid,
                    "title": title,
                    "index": idx,
                    "volume": val_str(&ch["volume_name"]),
                    "wordCount": val_u64(&ch["chapter_word_number"]),
                    "isVip": false,
                    "updatedAt": 0
                }));
                idx += 1;
            }
        }
    }

    serde_json::json!({
        "ok": true,
        "data": {
            "bookId": book_id,
            "chapters": chapters,
            "nextCursor": null,
            "hasMore": false
        },
        "error": null
    })
    .to_string()
}

fn html_to_paragraphs(raw: &str) -> Vec<serde_json::Value> {
    let normalized = raw
        .replace("</p>", "\n")
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n");
    let mut stripped = String::with_capacity(normalized.len());
    let mut in_tag = false;
    for ch in normalized.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => stripped.push(ch),
            _ => {}
        }
    }
    stripped
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::json!({ "type": "paragraph", "text": l }))
        .collect()
}

fn handle_content(req_json: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(req_json).unwrap_or_default();
    let book_id = val_str(&v["bookId"]);
    let chapter_id = val_str(&v["chapterId"]);
    if chapter_id.is_empty() {
        return err_json("INVALID_ARGUMENT", "chapterId is required", false);
    }
    let url = format!(
        "https://api5-normal-sinfonlineb.fqnovel.com/reading/reader/full/v?item_id={}",
        url_encode(&chapter_id)
    );
    let upstream = match signed_get_json(&url) {
        Ok(v) => v,
        Err(e) => return err_json("UPSTREAM_ERROR", &e, true),
    };
    let d = &upstream["data"];
    let title = val_str(&d["title"]);
    let raw_content = val_str(&d["content"]);
    if raw_content.is_empty() {
        return err_json("NOT_FOUND", "chapter content is empty", true);
    }
    let blocks = html_to_paragraphs(&raw_content);
    serde_json::json!({
        "ok": true,
        "data": {
            "bookId": book_id,
            "chapterId": chapter_id,
            "title": title,
            "blocks": blocks
        },
        "error": null
    })
    .to_string()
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

    let resp = match op {
        "meta" => r#"{"ok":true,"data":{"id":"org.fqapp.novel_official","apiVersion":"1.0","capabilities":["search","detail","chapters","content"]},"error":null}"#.to_string(),
        "search" => handle_search(req),
        "detail" => handle_detail(req),
        "chapters" => handle_chapters(req),
        "content" => handle_content(req),
        _ => err_json("UNSUPPORTED_OP", "Unknown op", false),
    };
    return_bytes(resp.as_bytes())
}
