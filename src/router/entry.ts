// 首次进入落点判定：独立成纯函数，既让 router/index.ts 的守卫保持一行，
// 又能在 node 环境下单测（router/index.ts 顶层有 createWebHashHistory，依赖浏览器环境）。

/**
 * 决定是否把启动导航从档案架重定向到收集箱。
 *
 * 仅当三个条件同时满足：
 * - 初始导航（from.name 为 undefined，之后的页内跳转 from 都有 name）
 * - 目标是档案架首页 '/'
 * - 档案架为空（此时唯一有意义的动作就是去收集箱收票据）
 *
 * 返回重定向位置；不干预时返回 null。
 * 注意只拦启动这一次：之后用户点「行程档案」仍能看到空状态引导，不会被弹回。
 */
export function resolveInitialEntry(
  toPath: string,
  fromName: string | symbol | null | undefined,
  archiveEmpty: boolean,
): { path: string; replace: true } | null {
  if (fromName !== undefined || toPath !== '/' || !archiveEmpty) return null
  return { path: '/inbox', replace: true }
}
