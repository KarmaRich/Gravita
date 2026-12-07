/**
 * Gravita 下载助手 - Manifest V3 后台 Service Worker
 * 特性：
 * 1. 监听 onDeterminingFilename 自动拦截 302 重定向与 Content-Disposition 真实文件名并透传 Cookie/Referer/UA
 * 2. 借鉴 IDM 机制：通过 webRequest.onHeadersReceived 实时嗅探每个标签页的 video/audio/m3u8 媒体流并显示角标
 * 3. 支持按住 Alt 键点击下载链接临时绕过拦截（放行给浏览器原生下载）
 * 4. 支持单链接右键下载与划词/整页批量提取下载
 */

import { DEFAULT_CONFIG, buildDownloadHeaders, shouldInterceptDownload } from "./filter.js";
import { dispatchToDesktop } from "./bridge.js";

const MENU_ID = "idm-aria2-download-link";
const MENU_BATCH_ID = "idm-aria2-download-all-links";

/** 每个标签页通过 webRequest 嗅探到的媒体资源缓存: tabId -> Map<url, MediaItem> */
const tabMediaMap = new Map();

/** 按住 Alt 键临时绕过拦截的截止时间戳 (ms) */
let altBypassUntil = 0;

async function loadConfig() {
  const stored = await chrome.storage.local.get("config");
  return { ...DEFAULT_CONFIG, ...(stored.config || {}) };
}

async function getCookieHeader(url) {
  try {
    const cookies = await chrome.cookies.getAll({ url });
    return cookies.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return "";
  }
}

function updateTabBadge(tabId) {
  if (tabId < 0) return;
  const items = tabMediaMap.get(tabId);
  const count = items ? items.size : 0;
  chrome.action.setBadgeText({ tabId, text: count > 0 ? String(count) : "" }, () => {
    void chrome.runtime.lastError;
  });
  if (count > 0) {
    chrome.action.setBadgeBackgroundColor({ tabId, color: "#2563eb" }, () => {
      void chrome.runtime.lastError;
    });
  }
}

function inferMediaExt(contentType, url) {
  const ct = (contentType || "").toLowerCase();
  if (ct.includes("mp4")) return "mp4";
  if (ct.includes("webm")) return "webm";
  if (ct.includes("x-flv") || ct.includes("flv")) return "flv";
  if (ct.includes("mpegurl") || url.toLowerCase().includes(".m3u8")) return "m3u8";
  if (ct.includes("mpeg") || ct.includes("mp3")) return "mp3";
  if (ct.includes("aac") || ct.includes("m4a")) return "m4a";
  if (ct.includes("ogg")) return "ogg";
  if (ct.includes("wav")) return "wav";
  try {
    const path = new URL(url).pathname;
    const m = path.match(/\.([a-z0-9]{2,5})$/i);
    if (m) return m[1].toLowerCase();
  } catch {
    // ignore
  }
  return "mp4";
}

// 监听网络响应头：嗅探网页中的真实视频/音频流（即使前端 <video> 使用了 blob: 或隐藏播放器）
chrome.webRequest.onHeadersReceived.addListener(
  (details) => {
    if (details.tabId < 0 || !details.url || !details.url.startsWith("http")) return;
    const headers = details.responseHeaders || [];
    const getHeader = (name) =>
      headers.find((h) => h.name && h.name.toLowerCase() === name)?.value || "";

    const contentType = getHeader("content-type").toLowerCase();
    const contentLength = Number.parseInt(getHeader("content-length"), 10) || 0;
    const lowerUrl = details.url.toLowerCase();

    const isMediaMime =
      contentType.startsWith("video/") ||
      contentType.startsWith("audio/") ||
      contentType.includes("mpegurl") ||
      contentType.includes("x-mpegurl");
    const isMediaUrl = /\.(mp4|webm|mkv|flv|m3u8|mp3|m4a|flac)(\?|$)/i.test(lowerUrl);

    if (!isMediaMime && !isMediaUrl) return;
    // 过滤极小的探针/分片心跳包（m3u8 索引文件除外）
    const isPlaylist = contentType.includes("mpegurl") || lowerUrl.includes(".m3u8");
    if (!isPlaylist && contentLength > 0 && contentLength < 64 * 1024) return;

    const ext = inferMediaExt(contentType, details.url);
    let filename = `media_${Date.now()}.${ext}`;
    try {
      const seg = decodeURIComponent(new URL(details.url).pathname.split("/").pop() || "");
      if (seg && seg.length <= 120) {
        filename = seg.includes(".") ? seg : `${seg}.${ext}`;
      }
    } catch {
      // ignore
    }

    if (!tabMediaMap.has(details.tabId)) {
      tabMediaMap.set(details.tabId, new Map());
    }
    const map = tabMediaMap.get(details.tabId);
    if (map.size >= 30 && !map.has(details.url)) {
      const firstKey = map.keys().next().value;
      map.delete(firstKey);
    }
    map.set(details.url, {
      url: details.url,
      filename,
      contentType: contentType.split(";")[0] || `video/${ext}`,
      size: contentLength,
      ext,
      referer: details.initiator || details.documentUrl || "",
      detectedAt: Date.now(),
    });
    updateTabBadge(details.tabId);
  },
  { urls: ["http://*/*", "https://*/*"] },
  ["responseHeaders"]
);

// 标签页关闭或重新加载时清理媒体缓存
chrome.tabs.onRemoved.addListener((tabId) => {
  tabMediaMap.delete(tabId);
});
chrome.tabs.onUpdated.addListener((tabId, changeInfo) => {
  if (changeInfo.status === "loading") {
    tabMediaMap.delete(tabId);
    updateTabBadge(tabId);
  }
});

// 插件安装/更新时注册右键菜单
chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: MENU_ID,
      title: "使用 Gravita 下载此链接",
      contexts: ["link", "image", "video", "audio"],
    });
    chrome.contextMenus.create({
      id: MENU_BATCH_ID,
      title: "使用 Gravita 下载当前选中/页面全部可下载链接",
      contexts: ["page", "selection"],
    });
  });
});

async function forwardSingleUrl(url, referer, filename = null) {
  const config = await loadConfig();
  const cookie = await getCookieHeader(url);
  const headers = buildDownloadHeaders({
    referer,
    userAgent: navigator.userAgent,
    cookie,
  });

  return dispatchToDesktop(config.desktopEndpoint, config.token, {
    url,
    filename,
    save_dir: null,
    headers,
    auto_start: true,
  });
}

// 接收来自 content_script 与 popup 的消息（视频下载、Alt 绕过信号、查询当前页嗅探到的媒体列表）
chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  if (!message || typeof message !== "object") return false;

  if (message.type === "IDM_ALT_BYPASS") {
    altBypassUntil = Date.now() + 2500;
    sendResponse({ ok: true });
    return false;
  }

  if (message.type === "IDM_GET_TAB_MEDIA") {
    const tabId = typeof message.tabId === "number" ? message.tabId : sender?.tab?.id;
    const list =
      typeof tabId === "number" && tabMediaMap.has(tabId)
        ? Array.from(tabMediaMap.get(tabId).values()).sort((a, b) => b.size - a.size)
        : [];
    sendResponse({ items: list });
    return false;
  }

  if (message.type === "IDM_DOWNLOAD_URLS" && Array.isArray(message.urls)) {
    const referer = sender?.tab?.url || message.referer || "";
    (async () => {
      let count = 0;
      for (const item of message.urls) {
        const u = typeof item === "string" ? item : item?.url;
        const name = typeof item === "object" ? item?.filename || null : null;
        const itemRef = typeof item === "object" && item?.referer ? item.referer : referer;
        if (u && (await forwardSingleUrl(u, itemRef, name))) {
          count += 1;
        }
      }
      sendResponse({ ok: true, count });
    })();
    return true;
  }
  return false;
});

// 右键菜单点击：单个直链转发或唤醒页面链接批量提取
chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (info.menuItemId === MENU_ID) {
    const url = info.linkUrl || info.srcUrl;
    if (!url) return;
    await forwardSingleUrl(url, tab?.url || info.pageUrl);
    return;
  }

  if (info.menuItemId === MENU_BATCH_ID && tab?.id) {
    try {
      const resp = await chrome.tabs.sendMessage(tab.id, {
        type: "IDM_COLLECT_PAGE_LINKS",
      });
      if (resp && Array.isArray(resp.urls)) {
        for (const u of resp.urls) {
          await forwardSingleUrl(u, tab.url || info.pageUrl);
        }
      }
    } catch {
      // 忽略受保护的 chrome:// 页面异常
    }
  }
});

// 监听 onDeterminingFilename：此时浏览器已完成 302 重定向并解析出 Content-Disposition 真实文件名
chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
  let suggested = false;
  const safeSuggest = () => {
    if (suggested) return;
    suggested = true;
    try {
      suggest();
    } catch {
      // 忽略下载已被取消后的回调异常
    }
  };

  // 若用户按住了 Alt 键点击下载，临时放行给浏览器原生下载
  if (Date.now() < altBypassUntil) {
    safeSuggest();
    return;
  }

  const url = item.finalUrl || item.url;
  if (!url) {
    safeSuggest();
    return;
  }

  (async () => {
    const config = await loadConfig();
    const candidate = {
      url,
      filename: item.filename || "",
      fileSize: typeof item.fileSize === "number" ? item.fileSize : -1,
      mime: item.mime || "",
    };

    if (!shouldInterceptDownload(candidate, config)) {
      safeSuggest();
      return;
    }

    const cookie = await getCookieHeader(url);
    const headers = buildDownloadHeaders({
      referer: item.referrer,
      userAgent: navigator.userAgent,
      cookie,
    });

    const accepted = await dispatchToDesktop(config.desktopEndpoint, config.token, {
      url,
      filename: item.filename ? item.filename.split(/[\\/]/).pop() : null,
      save_dir: null,
      headers,
      auto_start: true,
    });

    safeSuggest();

    if (accepted) {
      chrome.downloads.cancel(item.id, () => {
        void chrome.runtime.lastError;
        chrome.downloads.erase({ id: item.id }, () => {
          void chrome.runtime.lastError;
        });
      });
    }
  })();

  return true;
});
