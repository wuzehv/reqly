# Reqly 项目协作说明

- 界面文字统一沿用 `src/styles.css` 中的 `--font-sans`。新增组件、提示和错误详情时，继承界面默认字体，或复用该变量。
- 只有用户明确要求调整字体时，才修改现有字体设置。
- 所有界面按钮都必须配有与操作含义一致的图标，统一使用 `@lucide/vue`。带文字的按钮保留文字标签，纯图标按钮提供可访问名称。执行中可用加载指示器替换图标。
- 按钮样式统一复用 `src/styles.css` 中的公共类。普通操作使用 `.dialog-button`，主操作使用 `.primary-button`。脚本页面的关闭和备份列表的删除入口统一使用 `.dialog-button.danger-outline`，保持相同的尺寸、边框、图标间距、悬停样式和主题适配。确认删除等危险操作使用 `.dialog-button.danger-confirm`。
