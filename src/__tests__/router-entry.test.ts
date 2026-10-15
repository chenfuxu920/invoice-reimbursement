import { describe, it, expect } from 'vitest'
import { resolveInitialEntry } from '../router/entry'

describe('首次进入落点判定 resolveInitialEntry', () => {
  it('启动进入档案架且档案为空 → 重定向到收集箱（replace）', () => {
    expect(resolveInitialEntry('/', undefined, true)).toEqual({ path: '/inbox', replace: true })
  })

  it('启动进入档案架但档案非空 → 不干预，留在档案架', () => {
    expect(resolveInitialEntry('/', undefined, false)).toBeNull()
  })

  it('启动后页内跳转回档案架（from 有 name）→ 即使为空也不弹回收集箱', () => {
    expect(resolveInitialEntry('/', 'inbox', true)).toBeNull()
  })

  it('启动直接进入收集箱等其他路径 → 不干预', () => {
    expect(resolveInitialEntry('/inbox', undefined, true)).toBeNull()
    expect(resolveInitialEntry('/settings', undefined, true)).toBeNull()
  })
})
