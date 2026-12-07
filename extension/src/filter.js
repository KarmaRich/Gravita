/**
 * 浏览器下载拦截过滤规则与请求头组装模块
 * 借鉴 IDM 智能拦截策略：
 * - 默认采用「智能全量接管模式」（extensions 留空时）：拦截所有浏览器触发的 HTTP/HTTPS 下载，
 *   自动排除前端导出/网页类小文件（html/json/csv/svg 等）、低于最小大小阈值的文件及排除域名。
 * - 若用户手动填写了扩展名白名单（如 zip, mp4），则按用户自定义白名单精准过滤。
 */

/** 默认不拦截的网页/前端本地导出文本类扩展名 */
export const IGNORED_EXTENSIONS = [
  "html", "htm", "xhtml", "mhtml",
  "json", "xml", "csv", "ics", "svg", "css", "js", "mjs",
];

export const DEFAULT_CONFIG = {
  /** 是否开启自动下载拦截 */
  enabled: true,
  /** 桌面端本地 BridgeServer 地址 */
  desktopEndpoint: "http://127.0.0.1:16800",
  /** 可选鉴权 Token（对应桌面端 bridge_token） */
  token: "",
  /** 最小拦截文件大小（字节），默认 1 MB（未知大小 fileSize < 0 时仍放行拦截） */
  minFileSizeBytes: 1024 * 1024,
  /**
   * 可选自定义拦截扩展名白名单（小写，不含点号）。
   * 留空数组 [] 表示「智能全量接管模式」（推荐，自动接管 .ipa/.deb/.dmg/无后缀直链等所有下载文件）。
   */
  extensions: [],
  /** 不拦截的域名黑名单 */
  excludedDomains: [],
};

/**
 * 判断某个下载请求是否应当被插件拦截并转发给桌面端
 */
export function shouldInterceptDownload(candidate, config = DEFAULT_CONFIG) {
  if (!config.enabled) {
    return false;
  }

  let parsedUrl;
  try {
    parsedUrl = new URL(candidate.url);
  } catch {
    return false;
  }
  if (parsedUrl.protocol !== "http:" && parsedUrl.protocol !== "https:") {
    return false;
  }

  const host = parsedUrl.hostname.toLowerCase();
  if (
    (config.excludedDomains || []).some(
      (d) => d && (host === d.toLowerCase() || host.endsWith(`.${d.toLowerCase()}`))
    )
  ) {
    return false;
  }

  if (
    typeof candidate.fileSize === "number" &&
    candidate.fileSize >= 0 &&
    candidate.fileSize < config.minFileSizeBytes
  ) {
    return false;
  }

  const name = extractFilename(candidate, parsedUrl);
  const dotIdx = name.lastIndexOf(".");
  const ext =
    dotIdx > 0 && dotIdx < name.length - 1 ? name.slice(dotIdx + 1).toLowerCase() : "";

  const customExts = (config.extensions || []).filter(Boolean);
  if (customExts.length > 0) {
    return ext !== "" && customExts.includes(ext);
  }

  // 智能全量接管模式：自动排除网页/前端小文本文件，其余所有浏览器触发的下载（含 .ipa / .deb / 无后缀直链）一律接管
  if (ext && IGNORED_EXTENSIONS.includes(ext)) {
    return false;
  }
  const mime = (candidate.mime || "").toLowerCase();
  if (mime.startsWith("text/html") || mime === "image/svg+xml") {
    return false;
  }
  return true;
}

/**
 * 提取候选下载的真实文件名（优先浏览器解析出的 filename，其次 URL 查询参数中的 response-content-disposition，最后 URL 路径）
 */
export function extractFilename(candidate, parsedUrl) {
  if (candidate.filename) {
    return candidate.filename.split(/[\\/]/).pop() || "";
  }
  const rcd = parsedUrl.searchParams.get("response-content-disposition");
  if (rcd) {
    const match = rcd.match(/filename\*?=(?:UTF-8''|")?([^";]+)/i);
    if (match?.[1]) {
      try {
        return decodeURIComponent(match[1].trim());
      } catch {
        return match[1].trim();
      }
    }
  }
  return parsedUrl.pathname.split("/").pop() || "";
}

/**
 * 组装透传给桌面端 / aria2 的 HTTP 请求头数组
 */
export function buildDownloadHeaders({ referer, userAgent, cookie } = {}) {
  const headers = [];
  if (referer) headers.push(`Referer: ${referer}`);
  if (userAgent) headers.push(`User-Agent: ${userAgent}`);
  if (cookie) headers.push(`Cookie: ${cookie}`);
  return headers;
}
