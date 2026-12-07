/**
 * 插件 Popup 面板交互脚本：展示桌面端在线状态并持久化拦截规则
 */

import { DEFAULT_CONFIG } from "./filter.js";
import { checkDesktopHealth } from "./bridge.js";

const $ = (id) => document.getElementById(id);

async function refreshHealth(endpoint) {
  const badge = $("status");
  const ok = await checkDesktopHealth(endpoint);
  badge.textContent = ok ? "● 桌面端在线" : "○ 桌面端离线";
  badge.className = `badge ${ok ? "online" : "offline"}`;
}

function formatBytes(bytes) {
  if (!bytes || bytes <= 0) return "";
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${bytes} B`;
}

async function loadSniffedMedia() {
  try {
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    if (!tab?.id) return;
    chrome.runtime.sendMessage({ type: "IDM_GET_TAB_MEDIA", tabId: tab.id }, (resp) => {
      void chrome.runtime.lastError;
      const items = resp?.items || [];
      const box = $("mediaBox");
      const list = $("mediaList");
      if (!box || !list || items.length === 0) return;

      $("mediaTitle").textContent = `🎬 当前页面嗅探到 ${items.length} 个媒体资源`;
      list.innerHTML = "";
      for (const item of items.slice(0, 6)) {
        const row = document.createElement("div");
        row.className = "media-item";
        const name = document.createElement("span");
        name.className = "media-name";
        const sz = formatBytes(item.size);
        name.textContent = sz ? `[${item.ext.toUpperCase()} · ${sz}] ${item.filename}` : `[${item.ext.toUpperCase()}] ${item.filename}`;
        name.title = item.url;

        const btn = document.createElement("button");
        btn.className = "media-btn";
        btn.textContent = "下载";
        btn.addEventListener("click", () => {
          chrome.runtime.sendMessage(
            { type: "IDM_DOWNLOAD_URLS", urls: [item], referer: tab.url || item.referer },
            () => {
              void chrome.runtime.lastError;
              btn.textContent = "已发送";
              btn.disabled = true;
            }
          );
        });
        row.appendChild(name);
        row.appendChild(btn);
        list.appendChild(row);
      }
      box.style.display = "block";
    });
  } catch {
    // ignore
  }
}

async function init() {
  const stored = await chrome.storage.local.get("config");
  const cfg = { ...DEFAULT_CONFIG, ...(stored.config || {}) };

  $("enabled").checked = cfg.enabled;
  $("endpoint").value = cfg.desktopEndpoint;
  $("token").value = cfg.token || "";
  $("minSizeMb").value = (cfg.minFileSizeBytes / (1024 * 1024)).toString();
  $("extensions").value = (cfg.extensions || []).join(", ");
  $("excludedDomains").value = (cfg.excludedDomains || []).join(", ");

  await refreshHealth(cfg.desktopEndpoint);
  await loadSniffedMedia();

  $("saveBtn").addEventListener("click", async () => {
    const minMb = Math.max(0, Number.parseFloat($("minSizeMb").value) || 0);
    const nextConfig = {
      enabled: $("enabled").checked,
      desktopEndpoint: $("endpoint").value.trim() || DEFAULT_CONFIG.desktopEndpoint,
      token: $("token").value.trim(),
      minFileSizeBytes: Math.round(minMb * 1024 * 1024),
      extensions: $("extensions")
        .value.split(",")
        .map((s) => s.trim().toLowerCase().replace(/^\./, ""))
        .filter(Boolean),
      excludedDomains: $("excludedDomains")
        .value.split(",")
        .map((s) => s.trim().toLowerCase())
        .filter(Boolean),
    };

    await chrome.storage.local.set({ config: nextConfig });
    $("msg").textContent = "设置已保存";
    await refreshHealth(nextConfig.desktopEndpoint);
  });
}

init();
