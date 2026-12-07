/**
 * Gravita 网页内容注入脚本 (Content Script, all_frames: true)
 * 借鉴 IDM 扩展交互：
 * 1. 全局监听 Alt 键点击：按住 Alt 点击任意下载链接时通知后台临时绕过拦截，放行给浏览器原生下载
 * 2. 仿 IDM 视频右上角悬浮下载条：优先读取 <video> 直链，若为 blob: 流则自动向后台拉取 webRequest 嗅探到的真实媒体源
 * 3. 划词/整页批量提取可下载直链
 */

const DOWNLOADABLE_EXT_RE =
  /\.(zip|rar|7z|tar|gz|xz|exe|msi|dmg|apk|iso|mp4|mkv|avi|mov|webm|mp3|flac|wav|pdf|docx?|xlsx?|pptx?)(\?.*)?$/i;

function formatBytes(bytes) {
  if (!bytes || bytes <= 0) return "";
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${bytes} B`;
}

function collectDownloadableLinks() {
  const selection = window.getSelection();
  const urls = new Set();

  let anchors = [];
  if (selection && !selection.isCollapsed && selection.rangeCount > 0) {
    const container = document.createElement("div");
    for (let i = 0; i < selection.rangeCount; i++) {
      container.appendChild(selection.getRangeAt(i).cloneContents());
    }
    anchors = Array.from(container.querySelectorAll("a[href]"));
  } else {
    anchors = Array.from(document.querySelectorAll("a[href]"));
  }

  for (const a of anchors) {
    try {
      const resolved = new URL(a.getAttribute("href"), window.location.href).href;
      if (
        (resolved.startsWith("http://") || resolved.startsWith("https://")) &&
        DOWNLOADABLE_EXT_RE.test(resolved)
      ) {
        urls.add(resolved);
      }
    } catch {
      // ignore invalid href
    }
  }
  return Array.from(urls).slice(0, 50);
}

function resolveDirectVideoSrc(mediaEl) {
  const candidates = [mediaEl.currentSrc, mediaEl.src];
  for (const s of mediaEl.querySelectorAll("source[src]")) {
    candidates.push(s.src);
  }
  for (const raw of candidates) {
    if (
      raw &&
      (raw.startsWith("http://") || raw.startsWith("https://")) &&
      !raw.startsWith("blob:")
    ) {
      return raw;
    }
  }
  return null;
}

function querySniffedMedia() {
  return new Promise((resolve) => {
    try {
      chrome.runtime.sendMessage({ type: "IDM_GET_TAB_MEDIA" }, (resp) => {
        void chrome.runtime.lastError;
        resolve(resp?.items || []);
      });
    } catch {
      resolve([]);
    }
  });
}

function attachVideoGrabber() {
  const videos = document.querySelectorAll("video");
  for (const video of videos) {
    if (video.dataset.gravitaBound === "true") continue;
    video.dataset.gravitaBound = "true";

    const badge = document.createElement("button");
    badge.type = "button";
    badge.textContent = "⬇ 使用 Gravita 下载该视频";
    Object.assign(badge.style, {
      position: "fixed",
      zIndex: "2147483647",
      display: "none",
      padding: "5px 10px",
      fontSize: "12px",
      fontFamily: '"Segoe UI", sans-serif',
      color: "#ffffff",
      background: "linear-gradient(180deg, #2563eb, #1d4ed8)",
      border: "1px solid #93c5fd",
      borderRadius: "4px",
      boxShadow: "0 2px 8px rgba(0,0,0,0.3)",
      cursor: "pointer",
    });

    let activeCandidate = null;
    let hideTimer = null;

    const updatePosition = () => {
      const rect = video.getBoundingClientRect();
      if (rect.width < 120 || rect.height < 80) {
        badge.style.display = "none";
        return false;
      }
      badge.style.top = `${Math.max(6, rect.top + 8)}px`;
      badge.style.left = `${Math.max(6, rect.right - 230)}px`;
      return true;
    };

    video.addEventListener("mouseenter", async () => {
      if (hideTimer) clearTimeout(hideTimer);
      const direct = resolveDirectVideoSrc(video);
      if (direct) {
        activeCandidate = { url: direct, filename: null };
        badge.textContent = "⬇ 使用 Gravita 下载该视频";
      } else {
        const sniffed = await querySniffedMedia();
        if (sniffed.length > 0) {
          const top = sniffed[0];
          activeCandidate = { url: top.url, filename: top.filename, referer: top.referer };
          const sz = formatBytes(top.size);
          badge.textContent = sz
            ? `⬇ 下载该视频 (${top.ext.toUpperCase()} · ${sz})`
            : `⬇ 下载该视频 (${top.ext.toUpperCase()})`;
        } else {
          activeCandidate = null;
          badge.style.display = "none";
          return;
        }
      }
      if (updatePosition()) {
        badge.style.display = "block";
      }
    });

    const scheduleHide = () => {
      hideTimer = setTimeout(() => {
        badge.style.display = "none";
      }, 1500);
    };
    video.addEventListener("mouseleave", scheduleHide);
    badge.addEventListener("mouseenter", () => {
      if (hideTimer) clearTimeout(hideTimer);
    });
    badge.addEventListener("mouseleave", scheduleHide);

    badge.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (!activeCandidate?.url) return;
      chrome.runtime.sendMessage(
        {
          type: "IDM_DOWNLOAD_URLS",
          urls: [activeCandidate],
          referer: window.location.href,
        },
        () => {
          void chrome.runtime.lastError;
          badge.textContent = "✓ 已发送至 Gravita";
          setTimeout(() => {
            badge.style.display = "none";
          }, 1500);
        }
      );
    });

    document.body?.appendChild(badge);
  }
}

if (typeof window !== "undefined" && typeof document !== "undefined") {
  // 仿 IDM 快捷键：按住 Alt 键点击任意下载链接时临时绕过拦截
  document.addEventListener(
    "mousedown",
    (e) => {
      if (e.altKey) {
        try {
          chrome.runtime.sendMessage({ type: "IDM_ALT_BYPASS" }, () => {
            void chrome.runtime.lastError;
          });
        } catch {
          // ignore
        }
      }
    },
    true
  );

  attachVideoGrabber();
  const observer = new MutationObserver(() => attachVideoGrabber());
  if (document.documentElement) {
    observer.observe(document.documentElement, { childList: true, subtree: true });
  }

  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (msg && msg.type === "IDM_COLLECT_PAGE_LINKS") {
      sendResponse({ urls: collectDownloadableLinks() });
      return true;
    }
    return false;
  });
}
