import { createApp } from "vue";

const root = document.querySelector("#app");

function showStartupFailure() {
  const message = document.createElement("p");
  message.role = "alert";
  message.textContent = "Reqly 界面加载失败。";
  const retry = document.createElement("button");
  retry.textContent = "重新加载";
  retry.onclick = () => window.location.reload();
  root.replaceChildren(message, retry);
}

import("./App.vue").then(({ default: App }) => {
  const app = createApp(App);
  app.config.errorHandler = (error, _instance, info) => {
    console.error("Reqly 界面异常", info, error);
    queueMicrotask(() => {
      if (!root.firstElementChild) showStartupFailure();
    });
  };
  app.mount(root);
  if (!root.firstElementChild) showStartupFailure();
}).catch((error) => {
  console.error("Reqly 启动失败", error);
  showStartupFailure();
});
