import { createRouter, createWebHashHistory } from 'vue-router'
import TripsHomeView from '../views/TripsHomeView.vue'
import InboxView from '../views/InboxView.vue'
import TripDetailView from '../views/TripDetailView.vue'
import DebugView from '../views/DebugView.vue'
import SettingsView from '../views/SettingsView.vue'
import { useMatchStore } from '../stores/match'
import { resolveInitialEntry } from './entry'

// ponytail: 全部同步导入。Tauri 桌面应用体积小，同步导入让 Vite 启动时一次性编译所有模块，
// 避免 dev 模式下懒加载 chunk 首次切换时的按需编译/大 JS 解析导致切页卡几分钟。
const routes = [
  { path: '/', name: 'trips', component: TripsHomeView },
  { path: '/inbox', name: 'inbox', component: InboxView },
  { path: '/trip/:id', name: 'trip-detail', component: TripDetailView },
  { path: '/debug', name: 'debug', component: DebugView },
  { path: '/settings', name: 'settings', component: SettingsView },
]

export const router = createRouter({
  history: createWebHashHistory(),
  routes,
})

// 首次进入：档案架为空时默认落到收集箱——此时唯一有意义的动作就是收票据。
// 判定逻辑见 ./entry（纯函数，可单测）。
router.beforeEach((to, from) => {
  const matchStore = useMatchStore()
  return resolveInitialEntry(to.path, from.name, matchStore.matches.length === 0) ?? undefined
})
