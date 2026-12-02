import { createApp } from "vue";
import { pinia } from "./stores";
import { router } from "./router";
import App from "./App.vue";
import "./style.css";
import { initPersistence } from "./composables/persistence";
import { initShareIntake } from "./composables/shareIntake";

// 全局错误兜底：Android WebView 里未捕获的异常只会让页面静默白屏，
// 这里统一打到 console（wry 的 RustWebChromeClient.onConsoleMessage 会把 console
// 转到 logcat 的 Tauri/Console），便于 `adb logcat` 直接看到原因。
window.addEventListener("error", (e) => {
  console.error("[global] uncaught error:", e.message, e.filename, e.lineno, e.error);
});
window.addEventListener("unhandledrejection", (e) => {
  console.error("[global] unhandled rejection:", e.reason);
});

const app = createApp(App);
app.use(pinia);

/**
 * 启动流程。
 *
 * 用函数包起来而不是顶层 await：生产构建的 target 是 es2020，不支持 top-level await
 * （`vite build` 会直接报 "Top-level await is not available in the configured target
 * environment"）。dev 分支里那句 `await import("../dev/demoSeed")` 之所以一直没报，
 * 是因为 `import.meta.env.DEV` 在生产构建被替换成 false，整个 if 块被摇掉了。
 */
async function bootstrap() {
  // 持久化必须在挂载前完成：首屏要用还原出来的业务数据和文件库列表，
  // 否则会先渲染一帧空状态再跳变。失败也要继续启动，不能把用户卡在白屏。
  try {
    await initPersistence();
  } catch (e) {
    console.error("[boot] 持久化初始化失败，以空状态启动:", e);
  }

  // 分享接收：不阻塞首屏。内部先 listen 再 take，冷启动就被分享唤起时也能接住。
  void initShareIntake();

  // dev 演示数据：仅开发模式 + URL 带 ?demo 时注入（设计走查/截图验收用，生产构建不含）。
  // 必须在 app.use(router) 之前注入：首次进入守卫依据档案是否为空决定落点（见 router/index.ts）。
  if (import.meta.env.DEV) {
    const { shouldSeedDemo, seedDemoData } = await import("./dev/demoSeed");
    if (shouldSeedDemo()) seedDemoData();
  }

  app.use(router);
  app.mount("#app");
}

void bootstrap();
