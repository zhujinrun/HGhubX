# 视频源开发流程、避坑与上线自检清单

[插件开发入口](README.md) · [插件方法参考](methods.md) · [包格式与宿主接口](host.md) · [v1 类型声明](../../sdk/source-plugin/v1/index.d.ts)

本页面向编写或优化 HGhubX v1 联网视频源的开发者与 AI 助手：**按步骤执行，就能把一个目标站点做成导入即播、不崩不空的可用源**。所有规则均以当前客户端 QuickJS 沙箱和宿主实现为准。

> [!IMPORTANT]
> **六条不可违反的红线**
> 1. **先抓真实响应，再写代码**：禁止凭空猜接口路径、JSON 字段名、分页参数或播放地址；每一条解析规则都必须对照真实响应确认。
> 2. **绝不在 `source.js` 中使用 QuickJS 不存在的全局 API**：无 `fetch`、`URL`、`URLSearchParams`、`atob`/`btoa`、`Buffer`、`TextEncoder`/`TextDecoder`、`console`、`setTimeout`/`setInterval`、`AbortController`、`DOMParser`、`window`/`document`、`require`/`import`/`export`、`crypto` 及 `host.storage.remove`。这些写法在 Node.js 下能过静态语法检查，但在 HGhubX 里运行必报 `ReferenceError`。
> 3. **禁止把 `pack-source.mjs --check` 通过当作验收通过**：`--check` 只做 JSON 结构和 Node 语法离线检查，**不执行脚本、不连网、不测封面、不测播放**；必须完成第 5 步的严格沙箱实测与真实流探活。
> 4. **只改外部源插件，不改客户端本体**：禁止把任何目标站域名、密钥、规则写进 HGhubX 仓库代码。
> 5. **只声明已真正打通的能力**：拿不到真实数据的模块在 `manifest.capabilities` 中一律设为 `false`，禁止返回假数据、空壳函数或永远为空的列表。
> 6. **绝不吞错返回空数组**：超时、403/404/5xx、命中验证页、数据结构变更必须抛错；只有上游明确查询成功且确实 0 条结果时，才返回 `items: []`。

---

## 一、标准开发与优化 6 步流程

无论是新建源还是优化旧源，按以下 6 步依次推进，不要跳步。

### 第 1 步：实探目标站点（写代码前必须拿齐 6 项事实）

先用浏览器或命令行工具确认目标站点的真实链路，把下面 6 项逐一落实后再动笔：

1. **数据入口类型**：有公开 JSON API 优先用 JSON API；其次解析 SSR HTML 中内嵌的 JSON 状态（如页面脚本里的初始数据对象，用纯字符串/状态机解析，不要用 `eval`/`new Function`）；最后才用 `host.htmlQuery(html, selector)` 提取 DOM。
2. **列表与分页规律**：确认首页、各分类、地区/排序筛选的真实 URL 参数、第 1 页与第 2 页是否返回不同条目、总页数/总数字段、超出最大页码时上游是返回空列表还是循环返回第 1 页。
3. **搜索与冷门词行为**：分别测「热门词（应命中）」与「随机乱码词（应无结果）」。部分上游在无命中时会兜底返回最新影片列表，插件必须做相关性过滤，避免搜任何词都吐出一堆无关片子。
4. **详情与选集结构**：确认每集的真实集号 `ep_num`（正整数，从 1 起）、是否多线路/多源聚合、详情中是否直接带播放地址还是需要二次请求播放接口。
5. **媒体流与封面真链**：真实请求一次封面与播放流，确认：
   - 播放流是 HLS（`.m3u8`，响应体以 `#EXTM3U` 开头）还是 MP4 直链（`Range: bytes=0-1023` 返回 `206`），**不是** HTML 播放页或 `<iframe>` 链接。
   - **携带 `Referer: <baseUrl>/` 时能否正常返回 `200`/`206`**（HGhubX 本地媒体代理默认发送该 `Referer`）。若需要特定 `Referer`/`Origin`/`User-Agent`，通过 `PlayInfo.headers` 或 `manifest.media.imageHeaders` 显式声明。
   - HLS 主清单指向的子清单、AES `#EXT-X-KEY` 与首片 `.ts`/`.m4s` 均能拿到真实 `200`/`206` 字节；记录沿途跳转与分片涉及的所有域名，全部登记到 `manifest.network.mediaOrigins`。
   - 若上游是多源聚合站，**逐源实测真实播放可用率**：避开长期 403（地区限制）、404 死链或连接重置的坏线路，在列表与播放回退中优先选用实测健康的线路。
6. **反爬、Cookie 与加密判断**：
   - 默认保持 `network.mode: "http"` 即可：普通 `GET` 文本请求若命中 Cloudflare 等人机验证页，宿主已支持自动调起隔离 WebView 过检并回写 Cookie 与 `User-Agent`。
   - 仅当站点常规页面普遍依赖浏览器同源会话或前端脚本渲染时，再将 `network.mode` 设为 `"browser"`，或对单个需要渲染 DOM 的页面调用 `host.browserFetch({ url, render: true, waitForSelector })`。
   - 封面加密用 `manifest.media.imageDecrypt`；伪装图片头的 HLS/TS 用 `manifest.media.hlsUnwrap`；动态清单/密钥或字节级/CENC 流解密用 `PlayInfo.playlist` 与 `PlayInfo.decrypt`。

---

### 第 2 步：编写最小可用 `manifest.json`

直接从下面模板起步，按第 1 步实测结果删改字段：

```json
{
  "schemaVersion": 1,
  "id": "com.example.mysite",
  "name": "示例影视",
  "version": "1.0.0",
  "apiVersion": "1",
  "description": "一句话说明包含的频道、搜索范围与已知限制",
  "author": "your-name",
  "runtime": {
    "kind": "quickjs",
    "entry": "source.js"
  },
  "network": {
    "origins": [
      "https://api.example.com"
    ],
    "mediaOrigins": [
      "https://img.example.com",
      "https://*.cdn.example.com"
    ],
    "publishOrigins": []
  },
  "capabilities": {
    "home": true,
    "search": true,
    "catalog": {
      "categories": true,
      "topics": false,
      "tags": false,
      "rankings": false,
      "authors": false
    },
    "detail": {
      "episodes": true,
      "related": false,
      "comments": false
    },
    "playback": {
      "hls": true,
      "mp4": false,
      "subtitles": false
    },
    "posts": false,
    "account": false,
    "lines": false
  },
  "media": {
    "coverAspect": "portrait"
  }
}
```

关键注意事项：
- **`manifest.version`** 必须为三段数字 `major.minor.patch`（如 `1.0.0`），不可带 `v` 前缀或只写两段；优化旧源时保持 `id` 不变并递增 `version`。
- **`network.origins`**（最多 64 项）：写所有需要通过 `host.fetch`/`host.fetchAsync`/`host.browserFetch` 访问的业务 HTTPS origin（首个非通配符项是默认 `host.info.baseUrl`）。
- **`network.mediaOrigins`**（最多 64 项）：写所有封面、主/子 `.m3u8`、密钥与分片的 HTTPS origin（支持 `https://*.domain.tld`）。注意：**`mediaOrigins` 不会加入 `host.fetch` 白名单**；脚本内若要请求某域名，该域名必须在 `network.origins` 里。
- **`catalog.topics` 不可漏写**：当 `catalog.categories` 为 `true` 且省略 `catalog.topics` 时，客户端会兼容认为支持专题并请求 `topics()`。如果源没有专题，请显式写 `"topics": false`。
- **`media.coverAspect`**：竖版海报写 `"portrait"`，横版封面写 `"landscape"`，方图写 `"square"`，混排可写 `"auto"`。

---

### 第 3 步：设计稳定正整数 ID 与 `source.js` 骨架

#### 1. 稳定正整数 ID 选型（按优先级三选一）

客户端的收藏、观看历史、详情与播放都依赖**正的 JavaScript 安全整数**（`1 <= id <= Number.MAX_SAFE_INTEGER`），且重启、升级、未刷列表时必须能直接靠原 ID 打开详情和播放：

| 上游标识形态 | 推荐方案 | 示例 |
| --- | --- | --- |
| 纯正整数（≤ 15 位） | 直接转 `Number` 使用，**零存储** | `123456` → `123456` |
| 多源聚合「源代号 + 正整数」 | 固定源编号表双射编码，**零存储** | `sourceCode * 1e9 + vodId`（`Math.floor(id / 1e9)` 还原源，`id % 1e9` 还原原 ID） |
| 仅字符串 slug / UUID | 确定性双 32 位哈希 + 固定分桶映射（例如 4 桶 × 250 条，最多占 4 个 `host.storage` 键）；若可解码尽量不依赖存储 | 绝不每条影片单占一个键（`host.storage` 限 64 键、每值 32 KiB） |

> 禁止使用数组下标（`idx + 1`）、递增计数器、时间戳、随机数，也不要复制离线示例里「找不到就回退第一条（`|| items[0]`）」的写法。

#### 2. 可直接起步的联网 `source.js` 最小骨架

注意以下骨架完全不依赖 Node/浏览器全局 API，仅使用标准 ES 与 `host`：

```js
"use strict";

var UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

function getBaseUrl() {
  var fallback = (host.info && Array.isArray(host.info.origins) && host.info.origins[0]) || "https://api.example.com";
  return String((host.info && host.info.baseUrl) || fallback).replace(/\/+$/, "");
}

function absHttpsUrl(raw) {
  var s = String(raw || "").trim();
  if (!s) return "";
  if (s.indexOf("//") === 0) return "https:" + s;
  if (s.charAt(0) === "/") return getBaseUrl() + s;
  return s.replace(/^http:\/\//i, "https://");
}

function fetchJsonAsync(path) {
  return host.fetchAsync({
    url: getBaseUrl() + path,
    method: "GET",
    headers: { "User-Agent": UA, "Accept": "application/json", "Referer": getBaseUrl() + "/" },
    timeoutMs: 10000
  }).then(function (res) {
    if (!res.ok) throw new Error("HTTP " + res.status);
    try {
      return JSON.parse(String(res.text || "{}"));
    } catch (e) {
      throw new Error("上游返回内容不是有效 JSON");
    }
  });
}

function makeUserError(msg) {
  var err = new Error(String(msg));
  err.code = "APP_ERROR";
  return err;
}

function mapCard(row) {
  var id = Number(row && row.id);
  if (!Number.isSafeInteger(id) || id <= 0) return null;
  var eps = Math.max(1, parseInt(row.episode_count, 10) || 1);
  return {
    id: id,
    title: String(row.title || "").trim() || String(id),
    cover: absHttpsUrl(row.cover),
    description: String(row.description || "").trim(),
    tags: Array.isArray(row.tags) ? row.tags.map(String).filter(Boolean).slice(0, 6) : [],
    score: Number(row.score) || 0,
    episode_count: eps,
    total_episodes: Math.max(eps, parseInt(row.total_episodes, 10) || eps),
    hot: parseInt(row.hot, 10) || 0,
    like_count: parseInt(row.like_count, 10) || 0,
    collect_count: parseInt(row.collect_count, 10) || 0,
    comment_count: parseInt(row.comment_count, 10) || 0,
    is_finished: Boolean(row.is_finished),
    is_original: 0
  };
}

module.exports = {
  init: function () {
    return { ok: true };
  },

  home: function (input) {
    var page = Math.max(1, parseInt((input && input.page) || 1, 10) || 1);
    var size = Math.min(40, Math.max(1, parseInt((input && input.size) || 20, 10) || 20));
    return fetchJsonAsync("/api/list?page=" + page + "&size=" + size).then(function (data) {
      var rows = Array.isArray(data.list) ? data.list : [];
      var items = rows.map(mapCard).filter(Boolean);
      var total = Math.max(parseInt(data.total, 10) || 0, items.length);
      var pages = parseInt(data.pages, 10) || (total > 0 ? Math.ceil(total / size) : 0);
      if (pages > 0 && page > pages) items = [];
      return { items: items, pagination: { page: page, pages: pages, size: size, total: total } };
    });
  },

  search: function (input) {
    var q = String((input && input.q) || "").trim();
    var page = Math.max(1, parseInt((input && input.page) || 1, 10) || 1);
    var size = Math.min(40, Math.max(1, parseInt((input && input.size) || 20, 10) || 20));
    if (!q) {
      return { keyword: "", items: [], pagination: { page: 1, pages: 0, size: size, total: 0 } };
    }
    return fetchJsonAsync("/api/search?q=" + encodeURIComponent(q) + "&page=" + page + "&size=" + size).then(function (data) {
      var rows = Array.isArray(data.list) ? data.list : [];
      var items = rows.map(mapCard).filter(Boolean);
      var total = parseInt(data.total, 10) || items.length;
      var pages = parseInt(data.pages, 10) || (total > 0 ? Math.ceil(total / size) : 0);
      if (pages > 0 && page > pages) items = [];
      return { keyword: q, items: items, pagination: { page: page, pages: pages, size: size, total: total } };
    });
  },

  detail: function (input) {
    var id = Number(input && input.id);
    if (!Number.isSafeInteger(id) || id <= 0) throw makeUserError("无效影片编号");
    return fetchJsonAsync("/api/detail?id=" + id).then(function (data) {
      if (!data || !data.id) throw makeUserError("未找到该影片");
      var eps = (Array.isArray(data.episodes) ? data.episodes : []).map(function (e, i) {
        return {
          ep_num: parseInt(e.ep_num, 10) || (i + 1),
          title: String(e.title || ("第 " + (i + 1) + " 集")).trim(),
          duration: Math.max(0, parseInt(e.duration, 10) || 0),
          status: 1
        };
      });
      return {
        id: id,
        title: String(data.title || "").trim() || String(id),
        description: String(data.description || "").trim(),
        cover: absHttpsUrl(data.cover),
        tags: Array.isArray(data.tags) ? data.tags.map(String).filter(Boolean).slice(0, 6) : [],
        score: Number(data.score) || 0,
        episode_count: eps.length,
        total_episodes: Math.max(eps.length, parseInt(data.total_episodes, 10) || eps.length),
        episodes: eps,
        counts: {
          like: parseInt(data.like_count, 10) || 0,
          collect: parseInt(data.collect_count, 10) || 0,
          comment: parseInt(data.comment_count, 10) || 0,
          hot: parseInt(data.hot, 10) || 0
        },
        author: { id: 1, name: String(data.author_name || "官方").trim() || "官方", avatar: "" },
        duration: eps[0] ? eps[0].duration : 0,
        is_finished: Boolean(data.is_finished),
        is_original: 0
      };
    });
  },

  playback: function (input) {
    var id = Number(input && input.id);
    var ep = Math.max(1, parseInt((input && input.ep) || 1, 10) || 1);
    if (!Number.isSafeInteger(id) || id <= 0) throw makeUserError("无效影片编号");
    return fetchJsonAsync("/api/play?id=" + id + "&ep=" + ep).then(function (data) {
      var url = absHttpsUrl(data && data.url);
      if (!/^https:\/\//i.test(url)) throw makeUserError("未找到可用的播放地址");
      return {
        id: id,
        ep: ep,
        title: String((data && data.title) || ("第 " + ep + " 集")),
        duration: Math.max(0, parseInt(data && data.duration, 10) || 0),
        video_url: url,
        streams: { main: url }
      };
    });
  }
};
```

---

### 第 4 步：能力声明与导出方法 1:1 对照表

在 `manifest.capabilities` 中把某项设为 `true` 时，必须补齐右侧**全部**对应方法并避开易错点：

| `manifest.capabilities` 开关 | 必选导出方法 | 最容易写错的点 |
| --- | --- | --- |
| `home: true` | `home({ page, size })` | 客户端「检测」默认调它，**第 1 页必须至少返回 1 条**；翻页超出范围须返回 `items: []` |
| `search: true` | `search({ q, page, size, kind })` | 必须回传 `keyword: q`；无命中返回 `{ keyword: q, items: [], pagination: { page, pages: 0, size, total: 0 } }`；过滤上游兜底无关热榜 |
| `detail.episodes: true` | `detail({ id })` | `episodes[].ep_num` 是**正整数集号**（非 0 下标）；未知 ID 必须抛错，不要回退第 1 条 |
| `playback.hls` 或 `mp4: true` | `playback({ id, ep })` | 按 `ep`（真实集号）定位；直接返回上游 `https://` 地址，**切勿拼接 `/hls?u=` 或本地协议** |
| `catalog.categories: true` | `category({ cate, page, size, sort, order?, jsonOnly })` | 若不支持专题，**必须显式写 `"topics": false`**；`sort` 对应频道内二级分类，`order` 仅在声明顶层 `catalog.sorts` 时传入 |
| `catalog.topics: true` | `topics()`、`topic({ slug, page, size })` | `TopicCard` 须有 `id`、`slug`、`title`、`cover`；`topic()` 返回 `{ topic, videos }` |
| `catalog.tags: true` | `tags()`、`hotTags()`、`tagVideos({ tag, page, size, sort })` | **`tagVideos` 收到的 `tag` 是 `TagItem.name`（显示名），不是 `slug` 或 `id`**；`tags()` 建议填准 `video_count`，否则标准版会并发探测每个标签 |
| `catalog.rankings: true` | `rank({ kind })`、`searchHot()` | 两个方法缺一不可；条目影片编号字段是 **`video_id`**（不是 `id`，也不是排名 `1/2/3`），且必须能直接传给 `detail({ id })` |
| `catalog.authors: true` | `popularAuthors()`、`user()`、`userStats()`、`userVideos()` | 作者主页与列表均用稳定的正整数作者 ID |
| `detail.related: true` | `related({ id })` | 返回 `{ items: VideoCard[] }`，去重并排除失效条目 |
| `detail.comments: true` | `comments({ id, ep, page, size })`（有 `posts: true` 时补 `postComments`） | 返回 `{ ep, items, pagination }`；上游有点赞数/评论数时真实填充，勿全硬编码 `0` |
| `posts: true` | `posts()`、`post()`（按需补 `postCategories`/`postCategory`/`postTag`/`postPlayback`） | 同时需在 `search` 中处理 `kind: "post"` |
| `account: true` | `login()`、`logout()`、`me()` 与实际支持的互动/历史方法 | 登录态交由宿主 `SessionStore`（`host.auth.token`），勿存 `host.storage`；不支持的云端能力在 `manifest.account.features` 显式设 `false` |
| `lines: true` | `discoverMirrors()`、`probeLine({ baseUrl })` | `discoverMirrors` 只返回业务镜像 HTTPS origin，不返回媒体 CDN；`probeLine` 须验证业务接口真实可用 |

---

### 第 5 步：本地严格沙箱实测（含可直接复制运行的验证脚本）

**不要直接用 `node -e "require('./source.js')"` 测试**：Node.js 默认全局带着 `URL`、`fetch`、`Buffer`、`atob`、`console`、`setTimeout`，会彻底掩盖在 QuickJS 里必崩的 `ReferenceError`。

请把下面的验证脚本保存为临时脚本（例如 `/tmp/verify-source.mjs`），在仓库根目录运行 `node /tmp/verify-source.mjs <你的源目录>`。它会同时验证：
1. 隔离沙箱（刻意移除 Node/浏览器全局 API + 校验 `origins` 白名单与 `host.storage` 64 键/32 KiB 限额）。
2. 全能力接口返回结构、分页去重、越界页、搜索命中与冷门词无结果。
3. **全新冷沙箱**直调 `detail(id)` 与 `playback(id, ep)`（验证重启/收藏直开不依赖列表缓存）。
4. 真实封面与播放全链路探活（携带 `Referer: <baseUrl>/`，校验 `#EXTM3U` → 子清单 → `#EXT-X-KEY` → 首片 `.ts`/`.m4s`，或 MP4 `Range: bytes=0-1023` 返回 `206`）。

```js
// 用法：node /tmp/verify-source.mjs <源目录路径> [搜索测试词]
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";

const dir = path.resolve(process.argv[2] || ".");
const searchWord = process.argv[3] || "a";
const manifest = JSON.parse(fs.readFileSync(path.join(dir, "manifest.json"), "utf8"));
const entry = manifest.runtime?.entry && manifest.runtime.entry !== "inline" ? manifest.runtime.entry : "source.js";
const code = fs.readFileSync(path.join(dir, entry), "utf8");

function originAllowed(urlStr, list) {
  let u;
  try { u = new URL(urlStr); } catch { return false; }
  if (u.protocol !== "https:") return false;
  const h = u.hostname.toLowerCase();
  return (list || []).some((entry) => {
    if (entry.startsWith("https://*.")) {
      const suf = entry.slice(10).toLowerCase();
      return h.endsWith("." + suf);
    }
    try { return new URL(entry).origin.toLowerCase() === u.origin.toLowerCase(); } catch { return false; }
  });
}

function createStrictSandbox(storageMap) {
  const baseUrl = (manifest.network?.origins || []).find((o) => !o.includes("*")) || "";
  const doFetch = async (req) => {
    const url = String(req?.url || "");
    const allowed = [...(manifest.network?.origins || []), ...(manifest.network?.publishOrigins || [])];
    if (!originAllowed(url, allowed)) {
      throw new Error(`ORIGIN_NOT_ALLOWED: ${url}（必须在 manifest.network.origins 中声明，mediaOrigins 不计入）`);
    }
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), Math.min(20000, Math.max(2000, Number(req.timeoutMs) || 10000)));
    try {
      const headers = { ...(req.headers || {}) };
      if (req.cookies && typeof req.cookies === "string") headers.Cookie = req.cookies;
      else if (req.cookies && typeof req.cookies === "object") {
        headers.Cookie = Object.entries(req.cookies).filter(([, v]) => v != null).map(([k, v]) => `${k}=${v}`).join("; ");
      }
      const res = await fetch(url, {
        method: req.method || "GET",
        headers,
        body: ["POST", "PUT", "DELETE"].includes((req.method || "GET").toUpperCase()) ? req.body : undefined,
        redirect: req.redirect === "manual" ? "manual" : "follow",
        signal: ctrl.signal,
      });
      const buf = Buffer.from(await res.arrayBuffer());
      if (buf.length > 2 * 1024 * 1024) throw new Error("RESPONSE_TOO_LARGE (> 2 MiB)");
      return {
        ok: res.ok,
        status: res.status,
        url: res.url,
        headers: Object.fromEntries(res.headers.entries()),
        cookies: {},
        cookieHeader: "",
        text: req.responseType === "base64" ? "" : buf.toString("utf8"),
        bodyBase64: req.responseType === "base64" ? buf.toString("base64") : undefined,
      };
    } finally {
      clearTimeout(timer);
    }
  };
  let inflight = 0;
  const host = Object.freeze({
    info: Object.freeze({
      sourceId: manifest.id,
      name: manifest.name,
      version: manifest.version,
      baseUrl,
      origins: Object.freeze([...(manifest.network?.origins || [])]),
      mediaOrigins: Object.freeze([...(manifest.network?.mediaOrigins || [])]),
      publishOrigins: Object.freeze([...(manifest.network?.publishOrigins || [])]),
      networkMode: manifest.network?.mode === "browser" ? "browser" : "http",
      limits: Object.freeze({ maxHtmlBytes: 2 * 1024 * 1024, maxResponseBytes: 2 * 1024 * 1024, timeoutMs: 12000 }),
    }),
    auth: Object.freeze({ token: null }),
    fetch() { throw new Error("验证脚本建议优先使用 host.fetchAsync；如确需同步 host.fetch 请在真实客户端复验"); },
    fetchAsync(req) {
      if (inflight >= 8) return Promise.reject(new Error("TOO_MANY_INFLIGHT_FETCH_ASYNC (> 8)"));
      inflight += 1;
      return doFetch(req).finally(() => { inflight -= 1; });
    },
    browserFetch() { throw new Error("browserFetch 需在真实客户端中验收"); },
    htmlQuery() { throw new Error("如脚本依赖 htmlQuery，请在客户端内或引入 CSS 解析器测试"); },
    crypto: Object.freeze({
      md5Hex: (s) => crypto.createHash("md5").update(String(s ?? "")).digest("hex"),
      sha1Hex: (s) => crypto.createHash("sha1").update(String(s ?? "")).digest("hex"),
      sha256Hex: (s) => crypto.createHash("sha256").update(String(s ?? "")).digest("hex"),
      base64Encode: (s) => Buffer.from(String(s ?? ""), "utf8").toString("base64"),
      base64Decode: (s) => Buffer.from(String(s ?? ""), "base64").toString("utf8"),
      base64EncodeBytes: (b) => Buffer.from(b).toString("base64"),
      base64DecodeBytes: (s) => new Uint8Array(Buffer.from(String(s ?? ""), "base64")),
      utf8ToBytes: (s) => new Uint8Array(Buffer.from(String(s ?? ""), "utf8")),
      bytesToUtf8: (b) => Buffer.from(b).toString("utf8"),
      hexEncodeBytes: (b) => Buffer.from(b).toString("hex"),
      hexDecodeBytes: (s) => new Uint8Array(Buffer.from(String(s ?? ""), "hex")),
    }),
    storage: Object.freeze({
      get: (k) => (storageMap.has(String(k)) ? storageMap.get(String(k)) : null),
      set: (k, v) => {
        const key = String(k ?? "");
        if (Buffer.byteLength(key) > 128) throw new Error("STORAGE_KEY_TOO_LONG (> 128B)");
        if (v === null || v === undefined) { storageMap.delete(key); return; }
        const val = String(v);
        if (Buffer.byteLength(val) > 32 * 1024) throw new Error("STORAGE_VAL_TOO_LARGE (> 32 KiB)");
        if (!storageMap.has(key) && storageMap.size >= 64) throw new Error("STORAGE_QUOTA_EXCEEDED (> 64 keys)");
        storageMap.set(key, val);
      },
    }),
  });
  // 刻意不注入 URL / URLSearchParams / fetch / console / Buffer / atob / btoa / setTimeout / require
  const ctx = vm.createContext({ host });
  vm.runInContext(
    `const __mod = { exports: {} };\n(function(module, exports, host) {\n${code}\n})(__mod, __mod.exports, host);\n__mod.exports;`,
    ctx,
    { filename: entry, timeout: 12000 },
  );
  return vm.runInContext("__mod.exports", ctx);
}

async function probeMedia(playUrl, headers, isMp4) {
  const referer = headers?.Referer || (((manifest.network?.origins || []).find((o) => !o.includes("*")) || "") + "/");
  const reqHeaders = { "User-Agent": headers?.["User-Agent"] || "Mozilla/5.0", ...(referer !== "/" ? { Referer: referer } : {}), ...(headers?.Origin ? { Origin: headers.Origin } : {}) };
  const seenOrigins = new Set();
  const track = (u) => { try { seenOrigins.add(new URL(u).origin); } catch {} };
  track(playUrl);
  if (isMp4) {
    const r = await fetch(playUrl, { headers: { ...reqHeaders, Range: "bytes=0-1023" } });
    track(r.url);
    const buf = Buffer.from(await r.arrayBuffer());
    return { ok: (r.status === 200 || r.status === 206) && buf.length > 0, status: r.status, bytes: buf.length, unlisted: [...seenOrigins].filter((o) => !originAllowed(o + "/", manifest.network?.mediaOrigins)) };
  }
  const r1 = await fetch(playUrl, { headers: reqHeaders });
  track(r1.url);
  const t1 = await r1.text();
  if (!r1.ok || !t1.includes("#EXTM3U")) return { ok: false, stage: "master", status: r1.status };
  let mediaUrl = r1.url, mediaText = t1;
  const sub = t1.split(/\r?\n/).map((s) => s.trim()).find((l) => l && !l.startsWith("#") && /\.m3u8(\?|$)/i.test(l));
  if (sub) {
    const subUrl = new URL(sub, mediaUrl).toString();
    track(subUrl);
    const r2 = await fetch(subUrl, { headers: reqHeaders });
    track(r2.url);
    const t2 = await r2.text();
    if (!r2.ok || !t2.includes("#EXTM3U")) return { ok: false, stage: "variant", status: r2.status };
    mediaUrl = r2.url; mediaText = t2;
  }
  const lines = mediaText.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
  const keyLine = lines.find((l) => l.startsWith("#EXT-X-KEY:") && l.includes("URI="));
  if (keyLine) {
    const km = keyLine.match(/URI="([^"]+)"/);
    if (km) {
      const ku = new URL(km[1], mediaUrl).toString();
      track(ku);
      const rk = await fetch(ku, { headers: reqHeaders });
      track(rk.url);
      if (!rk.ok) return { ok: false, stage: "key", status: rk.status };
    }
  }
  const seg = lines.find((l) => !l.startsWith("#"));
  if (!seg) return { ok: false, stage: "empty_playlist", status: 200 };
  const su = new URL(seg, mediaUrl).toString();
  track(su);
  const rs = await fetch(su, { headers: reqHeaders });
  track(rs.url);
  const sb = Buffer.from(await rs.arrayBuffer());
  return {
    ok: (rs.status === 200 || rs.status === 206) && sb.length > 0,
    stage: "segment",
    status: rs.status,
    bytes: sb.length,
    unlisted: [...seenOrigins].filter((o) => !originAllowed(o + "/", manifest.network?.mediaOrigins)),
  };
}

const storage = new Map();
const src = createStrictSandbox(storage);
if (typeof src.init === "function") console.log("init:", await src.init({}));
let sampleId = 0;
let sampleCover = "";
if (manifest.capabilities?.home) {
  const h1 = await src.home({ page: 1, size: 20 });
  if (!Array.isArray(h1?.items) || h1.items.length < 1) throw new Error("home(1) 未返回任何条目");
  sampleId = h1.items[0].id;
  sampleCover = h1.items[0].cover || "";
  console.log("home(1):", h1.items.length, "items, first:", sampleId, h1.items[0].title, "pagination:", h1.pagination);
  if ((h1.pagination?.pages || 0) >= 2) {
    const h2 = await src.home({ page: 2, size: 20 });
    const s1 = new Set(h1.items.map((x) => x.id));
    const dups = (h2?.items || []).filter((x) => s1.has(x.id)).length;
    console.log("home(2):", h2?.items?.length, "items, dupWithPage1:", dups);
  }
}
const sr = await src.search({ q: searchWord, page: 1, size: 10, kind: "video" });
console.log(`search("${searchWord}"):`, sr?.items?.length, "keyword:", sr?.keyword);
if (!sampleId && sr?.items?.[0]) { sampleId = sr.items[0].id; sampleCover = sr.items[0].cover || ""; }
const miss = await src.search({ q: "__hghubx_no_match_998877__", page: 1, size: 10, kind: "video" });
console.log("search(无命中):", miss?.items?.length);
if (!sampleId) throw new Error("未拿到任何可测试的 sampleId");
if (/^https:\/\//i.test(sampleCover)) {
  const referer = ((manifest.network?.origins || []).find((o) => !o.includes("*")) || "") + "/";
  const rc = await fetch(sampleCover, { headers: { "User-Agent": "Mozilla/5.0", ...(referer !== "/" ? { Referer: referer } : {}) } });
  const cb = Buffer.from(await rc.arrayBuffer());
  console.log("cover probe:", sampleCover, "HTTP", rc.status, "bytes:", cb.length, "inMediaOrigins:", originAllowed(sampleCover, manifest.network?.mediaOrigins));
  if (!rc.ok || cb.length === 0) throw new Error(`封面探活失败: HTTP ${rc.status}`);
}

// 全新冷沙箱（不共享内存变量）直调 detail + playback
const coldSrc = createStrictSandbox(storage);
const det = await coldSrc.detail({ id: sampleId });
if (!det?.episodes?.length) throw new Error("detail() 未返回选集");
console.log("cold detail:", det.id, det.title, "episodes:", det.episodes.length, "firstEp:", det.episodes[0].ep_num);

if (manifest.capabilities?.playback?.hls || manifest.capabilities?.playback?.mp4) {
  const pb = await coldSrc.playback({ id: sampleId, ep: det.episodes[0].ep_num });
  const playUrl = pb?.video_url || pb?.streams?.main || "";
  if (!/^https:\/\//i.test(playUrl)) throw new Error("playback() 未返回有效的 https:// 播放地址");
  const isMp4 = !/\.m3u8(\?|$)/i.test(playUrl) && Boolean(manifest.capabilities?.playback?.mp4);
  const probe = await probeMedia(playUrl, pb.headers, isMp4);
  console.log("cold playback:", playUrl, "probe:", probe);
  if (!probe.ok) throw new Error(`播放真链探活失败: ${JSON.stringify(probe)}`);
  if (probe.unlisted?.length) throw new Error(`以下媒体域名未声明在 manifest.network.mediaOrigins: ${probe.unlisted.join(", ")}`);
}
console.log("ALL STRICT SANDBOX CHECKS PASSED, storage keys:", storage.size);
```

---

### 第 6 步：打包、成品校验与升级交付

```sh
node scripts/pack-source.mjs my-source --check
node scripts/pack-source.mjs my-source --out-dir /tmp/hghubx-source-out
node scripts/pack-source.mjs --check-package /tmp/hghubx-source-out/你的源ID-v1.0.0.json
```

打完包后，再直接从成品 `.json` 里取出 `pkg.code` 用严格沙箱冒烟一次，确认打包没有漏掉代码或改坏字段。

---

## 二、QuickJS 沙箱禁用 API 与替代速查表

HGhubX 的插件运行在纯净 QuickJS ECMAScript 沙箱中（非 Node.js、非浏览器）。下表左侧的写法一律**禁止出现在 `source.js` 中**：

| 禁止写法 | QuickJS 运行结果 | 正确替代写法 |
| --- | --- | --- |
| `fetch(...)` / `XMLHttpRequest` | `ReferenceError` | `host.fetch(req)` / `host.fetchAsync(req)` / `host.browserFetch(req)` |
| `new URL(u, base)` / `new URLSearchParams(...)` | `ReferenceError` | 字符串拼接 + `encodeURIComponent` / `decodeURIComponent` |
| `atob(...)` / `btoa(...)` | `ReferenceError` | `host.crypto.base64Decode` / `host.crypto.base64Encode` |
| `Buffer.from(...)` / `TextEncoder` / `TextDecoder` | `ReferenceError` | `host.crypto.utf8ToBytes` / `bytesToUtf8` / `base64DecodeBytes` / `base64EncodeBytes` / `hexDecodeBytes` / `hexEncodeBytes` |
| `console.log(...)` / `console.warn(...)` / `console.error(...)` | `ReferenceError` | 直接删除调试输出（也不要把敏感信息打进错误） |
| `setTimeout` / `setInterval` / `AbortController` | `ReferenceError` | 使用 `host.fetch` / `host.fetchAsync` 的 `timeoutMs` 参数 |
| `require(...)` / `import ...` / `export default` | `ReferenceError` 或语法错误 | 单文件自包含，末尾写 `module.exports = { ... }` |
| `DOMParser` / `document` / `window` | `ReferenceError` | `host.htmlQuery(html, selector)` |
| `crypto.subtle` / `crypto.createHash` | `ReferenceError` | `host.crypto.*`（完整列表见 [host.md](host.md#宿主接口)） |
| `host.storage.remove(k)` / `.delete(k)` / `.clear()` | `TypeError` | `host.storage.set(k, null)` |
| `eval(...)` / `new Function(...)` 解析上游脚本 | 高危且易被上游语法击穿 | 用正则或纯递归下降解析器提取 JSON/对象数据 |

---

## 三、高频翻车排查表（症状 → 根因 → 修法）

| 客户端现象 | 常见根因 | 正确修法 |
| --- | --- | --- |
| `--check` 通过，导入后一点就报 `SRC_RUNTIME: ... is not defined` | 脚本中残留了 `URL`、`console`、`atob`、`fetch`、`Buffer` 等非 QuickJS API | 按上节速查表替换，并用第 5 步严格沙箱脚本复跑 |
| 播放一直「失败重试」或转圈 | 未实测播放真链：拿到的是 HTML 播放页、`403` 地区封锁、`404` 死链、连接重置，或防盗链缺头 | 用 `Referer: <baseUrl>/` 实测整条 `.m3u8` → Key → 首片 `.ts`；多源聚合站避开坏线路并在 `playback` 自动切健康备用源；缺防盗链头通过 `PlayInfo.headers` 传入 |
| 「发现」页多个频道为空或超时 | 同步 `host.fetch` 串行打满 12 秒时限，或并发打爆上游聚合接口 | 改用 `host.fetchAsync`（单次调用并发 ≤ 8 路），避开重型聚合页直接请求轻量单源接口 |
| 封面全部裂图或白板 | 返回了 `//...` 或 `/img/...` 相对路径、使用了 `http://`、缺防盗链头或封面已加密 | 全部归一化为完整 `https://`；按需配置 `manifest.media.imageHeaders` + `imageHosts` 或 `manifest.media.imageDecrypt` |
| 搜索乱码词也返回一堆最新影片 | 上游不支持关键词或无命中时自动回退热榜 | 在插件内对返回结果做关键词相关性过滤，无匹配直接返回 `items: []` |
| 收藏/历史重启后打不开详情或播放 | 视频 ID 依赖临时下标、内存变量或浏览列表时才建的映射 | 改用上游数字 ID、双射编码或有界分桶持久化映射；冷沙箱直调 `detail`/`playback` 必须通过 |
| 选集总播第 1 集或集数错位 | `episodes[].ep_num` 写了 0 起始下标，或 `playback` 用 `episodes[ep]` 而非按 `ep_num` 查找 | `ep_num` 统一用 1 起始真实集号，`playback` 按 `ep_num === ep` 匹配 |
| 排行榜/热搜点不开或进错片 | 条目字段写成了 `id` 而不是 `video_id`，或把排名序号当成了 `video_id` | `rank` 与 `searchHot` 统一用 `video_id` 且与 `detail({ id })` 一致 |
| 标签页点开空白或加载极慢 | `tagVideos({ tag })` 用 `slug` 匹配而客户端传入的是 `name`；或 `tags()` 没填 `video_count` 触发并发探空 | `tagVideos` 按显示名 `name` 匹配（可兼容回退 `slug`）；`tags()` 填准 `video_count` |
| 下拉翻页无限重复第 1 页 | `pagination.pages`/`total` 写死或越界页未拦截 | 真实计算 `pages`/`total`，`page > pages` 时返回 `items: []` |

---

## 四、交付前强制自检清单

提交或交付源包前，必须逐项核对并全部满足；汇报结果时写清实际跑过的命令、实测条数/状态码与退出状态，**禁止把“看过代码”写成“已通过”**：

### 1. 清单与能力边界
- [ ] `manifest.schemaVersion === 1`、`manifest.apiVersion === "1"`、`manifest.runtime.kind === "quickjs"`。
- [ ] `manifest.version` 为三段数字 `x.y.z`（无 `v` 前缀）；更新旧源时 `manifest.id` 与旧版完全一致且版本号严格递增。
- [ ] 所有业务请求域名都在 `manifest.network.origins`（≤ 64 项）；所有封面、主/子清单、密钥与分片域名都在 `manifest.network.mediaOrigins`（≤ 64 项）。
- [ ] `manifest.capabilities` 中每个 `true` 项均已实现对应全部方法（未支持专题时显式写 `"topics": false`；无对应能力一律填 `false`）。

### 2. QuickJS 沙箱与代码规范
- [ ] `source.js` 全文检索确认**零出现**：`fetch(`（除 `host.fetch` / `host.fetchAsync` / `host.browserFetch`）、`new URL`、`URLSearchParams`、`atob(`、`btoa(`、`Buffer`、`TextEncoder`、`TextDecoder`、`console.`、`setTimeout`、`setInterval`、`AbortController`、`require(`、`import `、`export `、`DOMParser`、`host.storage.remove`。
- [ ] 不依赖全局变量跨调用持久化；使用 `host.storage` 时键数 ≤ 64、键长 ≤ 128 字节、单值 ≤ 32 KiB，绝不每条影片单占一键，绝不把账号登录 Cookie 写入 `host.storage`。
- [ ] 并发 `host.fetchAsync` 单次调用在途 ≤ 8 路、总未决 ≤ 32 路，常规业务调用在 12 秒时限内完成。
- [ ] 所有错误不吞异常、不伪造空成功，且错误信息与返回值不包含令牌、Cookie、代理凭据或查询参数秘密。

### 3. 核心业务与边界行为
- [ ] 首页第 1 页返回 ≥ 1 条有效卡片（保证客户端「检测」通过）；第 1 页与第 2 页无重复 ID；超出 `pages` 返回空数组。
- [ ] 列表、分类、搜索、榜单、专题返回的影片 ID 均为正安全整数，且同一影片在不同入口拥有同一 ID。
- [ ] 搜索命中词返回相关结果且回传 `keyword: q`；搜索冷门不存在词返回 `items: []`（不吐兜底热榜）。
- [ ] 在**全新冷沙箱**（无内存缓存、未先调 `home`）下，直接调用 `detail({ id })` 与 `playback({ id, ep })` 均能成功；传入不存在的 ID 时明确抛错，不回退列表第 1 条。
- [ ] 已声明的扩展接口（`category` 及全部频道/地区/排序、`topics`/`topic`、`tags`/`hotTags`/`tagVideos`、`rank`/`searchHot`、`related`、`comments`、`posts` 等）均已逐一实测通过。

### 4. 封面与播放真链验证
- [ ] 抽查至少 3 张封面 URL：均为绝对 `https://`，携带 `Referer: <baseUrl>/`（或声明的 `imageHeaders`）实测返回 `200` 且响应体为有效图片（或与 `imageDecrypt` 匹配）。
- [ ] 抽查首页/频道多条真实影片的 `playback()` 返回值：地址为绝对 `https://` 上游地址（非网页、非本地代理前缀），携带默认 `Referer` 或 `PlayInfo.headers` 实测整条链通过：
  - HLS：主 `.m3u8` `200` 且含 `#EXTM3U` → 变体子清单 `200`（如有）→ `#EXT-X-KEY` `200`（如有）→ 首片 `.ts`/`.m4s` `200`/`206`。
  - MP4：`Range: bytes=0-1023` 返回 `206`（或 `200`）且字节数 > 0。
- [ ] 多源聚合或有地区/死链问题的站点，首页与频道默认结果实测可播率达标，且失效旧 ID 能自动切换健康源。

### 5. 预检、打包与成品冒烟
- [ ] `node scripts/pack-source.mjs <源目录> --check` 退出码为 `0`。
- [ ] `node scripts/pack-source.mjs <源目录> --out-dir <输出目录>` 生成 `.json` 与 `.share.txt`，均未超过 2 MiB。
- [ ] `node scripts/pack-source.mjs --check-package <成品.json>` 退出码为 `0`。
- [ ] 直接加载成品 JSON 中的 `pkg.code` 在严格沙箱中冒烟 `init` → `home` → `detail` → `playback` 通过。
