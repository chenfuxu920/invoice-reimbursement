import { createApp } from "vue";
import { pinia } from "./stores";
import { router } from "./router";
import App from "./App.vue";
import "./style.css";

const app = createApp(App);
app.use(pinia);

// dev 演示数据：仅开发模式 + URL 带 ?demo 时注入（设计走查/截图验收用，生产构建不含）。
// 必须在 app.use(router) 之前注入：首次进入守卫依据档案是否为空决定落点（见 router/index.ts）。
if (import.meta.env.DEV) {
  const { shouldSeedDemo, seedDemoData } = await import("./dev/demoSeed");
  if (shouldSeedDemo()) seedDemoData();
}

app.use(router);

app.mount("#app");
