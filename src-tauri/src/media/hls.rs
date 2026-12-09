//! HLS playlist fetch and rewrite.

use crate::net::fetch_bytes_with_url;
use once_cell::sync::Lazy;
use percent_encoding::percent_decode_str;
#[cfg(test)]
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

static PL_LOADING: Lazy<Mutex<super::segment::FlightMap<Arc<String>>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/* ───────────────────────── HLS ───────────────────────── */

#[cfg(test)]
pub(super) fn enc(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}

pub(super) fn dec(s: &str) -> String {
    percent_decode_str(s).decode_utf8_lossy().to_string()
}

#[cfg(test)]
fn absolutize_parsed(base: Option<&url::Url>, target: &str) -> String {
    if target.starts_with("http://") || target.starts_with("https://") {
        return target.to_string();
    }
    if let Some(b) = base {
        if let Ok(j) = b.join(target) {
            return j.into();
        }
    }
    target.to_string()
}

#[cfg(test)]
fn map_uri_attributes(line: &str, mut rewrite: impl FnMut(&str) -> String) -> String {
    let Some((tag, attributes)) = crate::media_range::hls_attributes(line) else { return line.to_string(); };
    let mapped: Vec<String> = attributes.into_iter().map(|attribute| {
        if let Some((key, value)) = attribute.split_once('=') {
            if key.trim().to_ascii_uppercase().ends_with("URI") {
                if let Some(uri) = value.trim().strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
                    return format!("{}=\"{}\"", key.trim(), rewrite(uri));
                }
            }
        }
        attribute.to_string()
    }).collect();
    format!("{tag}:{}", mapped.join(","))
}

#[cfg(test)]
fn rewrite_uri_attr(line: &str, prefix: &str) -> String {
    map_uri_attributes(line, |uri| format!("{prefix}/seg?u={}", enc(uri)))
}

/// 取 m3u8 并把 key / 分片地址改写到本地协议。
pub async fn load_playlist(url: &str, prefix: &str, preheat: bool, skip_init: bool) -> Result<Arc<String>, String> {
    if crate::media_referer::is_inline_media_url(url) {
        let (text, base_url) = crate::media_referer::resolve_inline_playlist(url)
            .ok_or_else(|| "HTTP 404 inline playlist not found".to_string())?;
        let base = base_url.as_deref().unwrap_or("");
        return Ok(Arc::new(crate::media_range::rewrite_playlist_core_opts(url, base, &text, prefix, true, preheat, skip_init)));
    }
    // 缓存 key 要带请求作用域、解包声明与 prefix：同一份 m3u8 在不同 scheme 或配置代次下不混用
    let scope = crate::media_range::playlist_cache_scope();
    let cache_key = crate::media_range::playlist_cache_key(scope, prefix, url);
    if let Some(hit) = crate::media_range::get_cached_playlist(&cache_key) {
        if !preheat {
            crate::media_prefetch::activate_playlist_opts(url, skip_init);
        }
        return Ok(hit);
    }
    let key = cache_key.clone();
    super::segment::coalesce(&PL_LOADING, cache_key, move || async move {
        if let Some(hit) = crate::media_range::get_cached_playlist(&key) {
            if !preheat {
                crate::media_prefetch::activate_playlist_opts(url, skip_init);
            }
            return Ok(hit);
        }
        let (final_url, ctype, raw_bytes) = fetch_bytes_with_url(url).await?;
        let raw_bytes = crate::media_decrypt::transform_playlist_if_needed(url, raw_bytes).await?;
        let text = crate::media_unwrap::decode_playlist_response(&final_url, ctype.as_deref(), raw_bytes, scope.hls_unwrap).await?;
        let still_current = crate::media_range::playlist_cache_scope() == scope;
        let arc = Arc::new(crate::media_range::rewrite_playlist_core_opts(url, &final_url, &text, prefix, still_current, preheat, skip_init));
        crate::media_range::store_cached_playlist(scope, key, url, arc.clone());
        Ok(arc)
    }).await
}

pub(crate) fn rewrite_playlist(url: &str, text: &str, prefix: &str) -> String {
    crate::media_range::rewrite_playlist_core(url, url, text, prefix, true, false)
}

#[cfg(test)]
fn absolutize_uri_in_attr(base: &str, line: &str) -> String {
    let parsed = url::Url::parse(base).ok();
    map_uri_attributes(line, |uri| absolutize_parsed(parsed.as_ref(), uri))
}

pub(super) fn clear_cache() {
    crate::media_range::clear_playlist_cache();
}

pub(super) fn stats() -> (usize, usize, usize) {
    crate::media_range::playlist_cache_stats()
}

pub(super) fn set_limits(items: Option<usize>, bytes: Option<usize>) {
    crate::media_range::set_playlist_cache_limits(items, bytes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::LOCAL_ORIGIN;

    // 广告过滤是进程级开关，用例必须串行切换，避免并行测试互相干扰。
    static AD_FILTER_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn with_ad_filter(enabled: bool, run: impl FnOnce()) {
        let _guard = AD_FILTER_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::media_range::set_hls_ad_filter_enabled(enabled);
        run();
        crate::media_range::set_hls_ad_filter_enabled(false);
    }

    #[test]
    fn dateranges_keep_timing_and_scte_metadata_but_drop_external_resources() {
        let line = "#EXTM3U\n#EXT-X-DATERANGE:ID=\"event\",START-DATE=\"2026-11-07T00:00:00Z\",DURATION=4,SCTE35-OUT=0xFC,X-TEXT=\"a,b\",X-ASSET-URI=\"https://evil.example/ad\",X-ASSET-LIST=\"https://evil.example/list.json\"\n";
        let out = rewrite_playlist("https://cdn.example/master.m3u8", line, LOCAL_ORIGIN);
        assert!(out.contains("DURATION=4,SCTE35-OUT=0xFC,X-TEXT=\"a,b\""));
        assert!(out.contains("START-DATE="));
        assert!(!out.contains("evil.example") && !out.contains("X-ASSET"));
    }

    #[test]
    fn every_uri_attribute_is_rewritten_without_splitting_quoted_commas() {
        let line = "#EXT-X-MEDIA:NAME=\"audio,main\",URI=\"first.m3u8\",URI=\"second.m3u8\"";
        let absolute = absolutize_uri_in_attr("https://cdn.example/master.m3u8", line);
        let rewritten = rewrite_uri_attr(&absolute, LOCAL_ORIGIN);
        assert_eq!(
            rewritten.matches(&format!("{LOCAL_ORIGIN}/seg?u=")).count(),
            2
        );
        assert!(rewritten.contains("NAME=\"audio,main\""));
        assert!(!rewritten.contains("URI=\"https://"));
    }

    /// 离线回归：不再依赖带 auth_key 时效的真实上游地址（旧地址已过期，会 403）。
    /// 与真实播放列表同构：带签名的分片地址 + 加密 KEY + 相对路径分片。
    #[test]
    fn playlist_rewrite_works() {
        let base = "https://cdn.example/videos5/abc/abc.m3u8?auth_key=9999999999-0-0-deadbeef&v=3&via=test";
        let text = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin?auth_key=9999999999-0-0-deadbeef\"\n#EXTINF:4,\nseg-1.ts?auth_key=9999999999-0-0-deadbeef\n";
        let body = rewrite_playlist(base, text, LOCAL_ORIGIN);

        assert!(body.contains("#EXTM3U"), "not a playlist: {body}");
        assert!(
            body.contains(&format!("{LOCAL_ORIGIN}/seg?u=")),
            "segments not rewritten: {body}"
        );
        // 分片必须绝对化到源站，并保留签名查询串。
        assert!(
            body.contains("https%3A%2F%2Fcdn%2Eexample%2Fvideos5%2Fabc%2Fseg%2D1%2Ets%3Fauth%5Fkey%3D"),
            "segment not absolutized with query: {body}"
        );
        // 加密 KEY 也要走本地代理，否则 hls.js 会直接打源站被 CORS 拦住。
        assert!(
            body.contains("URI=\"") && body.contains("%2Fkey%2Ebin%3Fauth%5Fkey%3D"),
            "key uri not rewritten: {body}"
        );
        assert!(!body.contains("URI=\"key.bin"), "key uri left relative");
    }

    /// 离线回归：广告是 DISCONTINUITY 分隔的短块。过滤只删短块，
    /// 正文分片、头部 KEY 与 ENDLIST 必须保留；fixture 与实际清单同构。
    #[test]
    fn short_discontinuity_blocks_are_dropped_but_content_and_key_are_kept() {
        with_ad_filter(true, || {
        let base = "https://cdn.example/vod/abc/abc.m3u8?auth_key=9999999999-0-0-deadbeef";
        // 正文不启用隐式 IV AES-128：首块 KEY 用 NONE，避免删片影响解密。
        let mut text = String::from(
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:10\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-KEY:METHOD=NONE\n",
        );
        for i in 0..5 {
            text.push_str(&format!("#EXTINF:5,\nad-{i}.ts\n"));
        }
        text.push_str("#EXT-X-DISCONTINUITY\n#EXT-X-KEY:METHOD=NONE\n");
        for i in 0..3 {
            text.push_str(&format!("#EXTINF:100,\nmain-a-{i}.ts\n"));
        }
        text.push_str("#EXT-X-DISCONTINUITY\n#EXT-X-KEY:METHOD=NONE\n");
        for i in 0..5 {
            text.push_str(&format!("#EXTINF:5,\nad-{i}.ts\n"));
        }
        text.push_str("#EXT-X-DISCONTINUITY\n#EXT-X-KEY:METHOD=NONE\n");
        for i in 0..4 {
            text.push_str(&format!("#EXTINF:100,\nmain-b-{i}.ts\n"));
        }
        text.push_str("#EXT-X-ENDLIST\n");

        let out = rewrite_playlist(base, &text, LOCAL_ORIGIN);
        assert_eq!(
            out.matches("#EXTINF:").count(),
            7,
            "unexpected segment count: {out}"
        );
        assert!(out.contains("#EXT-X-ENDLIST"), "endlist dropped: {out}");
        assert!(
            out.contains("#EXT-X-KEY:METHOD=NONE"),
            "header key dropped: {out}"
        );
        assert!(!out.contains("ad%2D"), "ad segment kept: {out}");
        assert!(
            out.contains("main%2Da%2D0%2Ets"),
            "first content segment dropped: {out}"
        );
        assert!(
            out.contains("main%2Db%2D3%2Ets"),
            "tail content segment dropped: {out}"
        );
        // 首块广告连其后的 DISCONTINUITY 一起剔除；中间块的分隔符随块一起删除。
        assert_eq!(
            out.matches("#EXT-X-DISCONTINUITY").count(),
            1,
            "discontinuity boundary left behind: {out}"
        );
        });
    }

    /// 离线回归：短片 VOD 与直播清单不满足过滤条件，必须保持原样。
    #[test]
    fn short_vod_and_live_playlists_are_unchanged() {
        with_ad_filter(true, || {
        let base = "https://cdn.example/vod/abc/abc.m3u8";
        let short_vod = "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:25,\nshort-a.ts\n#EXT-X-DISCONTINUITY\n#EXTINF:30,\nshort-b.ts\n#EXT-X-ENDLIST\n";
        let out = rewrite_playlist(base, short_vod, LOCAL_ORIGIN);
        assert_eq!(
            out.matches("#EXTINF:").count(),
            2,
            "short vod filtered: {out}"
        );

        let live = "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:5,\nlive-a.ts\n#EXT-X-DISCONTINUITY\n#EXTINF:600,\nlive-b.ts\n";
        let out = rewrite_playlist(base, live, LOCAL_ORIGIN);
        assert_eq!(
            out.matches("#EXTINF:").count(),
            2,
            "live playlist filtered: {out}"
        );
        });
    }

    /// 离线回归：master 清单没有分片，广告过滤不得改变其变体结构。
    #[test]
    fn master_playlist_is_unchanged_by_ad_filtering() {
        with_ad_filter(true, || {
        let base = "https://cdn.example/vod/abc/master.m3u8";
        let text = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nv0.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=1400000,RESOLUTION=1280x720\nv1.m3u8\n";
        let out = rewrite_playlist(base, text, LOCAL_ORIGIN);
        assert_eq!(
            out.matches("#EXT-X-STREAM-INF:").count(),
            2,
            "master variants changed: {out}"
        );
        assert_eq!(
            out.matches("/seg?u=").count(),
            2,
            "variant urls changed: {out}"
        );
        });
    }

    /// 离线回归：开关关闭（默认）时，即使清单结构完全命中广告判据也必须原样保留。
    #[test]
    fn filter_disabled_keeps_ad_blocks_untouched() {
        with_ad_filter(false, || {
        let base = "https://cdn.example/vod/abc/abc.m3u8";
        let mut text = String::from(
            "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n",
        );
        for i in 0..5 {
            text.push_str(&format!("#EXTINF:5,\nad-{i}.ts\n"));
        }
        text.push_str("#EXT-X-DISCONTINUITY\n");
        for i in 0..3 {
            text.push_str(&format!("#EXTINF:100,\nmain-{i}.ts\n"));
        }
        text.push_str("#EXT-X-ENDLIST\n");
        let out = rewrite_playlist(base, &text, LOCAL_ORIGIN);
        assert_eq!(out.matches("#EXTINF:").count(), 8, "disabled filter removed segments");
        assert!(out.contains("ad%2D0%2Ets"), "disabled filter removed ad block");
        });
    }

    /// 离线回归：保留块使用无 IV 的 AES-128（RFC 8216 §5.2 隐式 IV）时，
    /// 删除分片会让后续序号前移破坏解密，因此必须放弃本次过滤。
    #[test]
    fn implicit_iv_aes_content_blocks_are_never_filtered() {
        with_ad_filter(true, || {
        let base = "https://cdn.example/vod/abc/abc.m3u8";
        let mut text = String::from(
            "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n",
        );
        for i in 0..5 {
            text.push_str(&format!("#EXTINF:5,\nad-{i}.ts\n"));
        }
        text.push_str("#EXT-X-DISCONTINUITY\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n");
        for i in 0..3 {
            text.push_str(&format!("#EXTINF:100,\nmain-{i}.ts\n"));
        }
        text.push_str("#EXT-X-ENDLIST\n");
        let out = rewrite_playlist(base, &text, LOCAL_ORIGIN);
        assert_eq!(
            out.matches("#EXTINF:").count(),
            8,
            "implicit IV AES-128 playlist was filtered: {out}"
        );
        assert!(out.contains("ad%2D0%2Ets"), "ad block removed from encrypted playlist");
        });
    }
}
