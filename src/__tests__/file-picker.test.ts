import { describe, it, expect, vi, beforeEach } from 'vitest'

const invokeMock = vi.fn()
const openMock = vi.fn()

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}))
vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: (...args: unknown[]) => openMock(...args),
}))

import { pickFile, pickFiles } from '../composables/filePicker'

/// 桌面分支：必须还是 plugin-dialog 的 open()，返回原生路径，绝不能触发 Android 字节通道
describe('文件选择：桌面走 plugin-dialog', () => {
  beforeEach(() => {
    invokeMock.mockReset()
    openMock.mockReset()
  })

  it('多选返回原生命中路径，且不调用后端物化命令', async () => {
    openMock.mockResolvedValue(['C:\\票据\\a.pdf', 'C:\\账单\\b.xlsx'])
    const filters = [{ name: '发票与账单', extensions: ['pdf', 'xlsx'] }]

    const paths = await pickFiles({ multiple: true, filters, accept: 'application/pdf' })

    expect(paths).toEqual(['C:\\票据\\a.pdf', 'C:\\账单\\b.xlsx'])
    expect(openMock).toHaveBeenCalledTimes(1)
    expect(openMock).toHaveBeenCalledWith({
      title: undefined,
      multiple: true,
      filters,
    })
    expect(invokeMock).not.toHaveBeenCalled()
  })

  it('单选返回单元素数组，pickFile 取首项', async () => {
    openMock.mockResolvedValue('C:\\票据\\a.pdf')
    expect(await pickFiles({ multiple: false })).toEqual(['C:\\票据\\a.pdf'])

    openMock.mockResolvedValue('C:\\账单\\b.xlsx')
    expect(await pickFile({ multiple: false })).toBe('C:\\账单\\b.xlsx')
  })

  it('用户取消返回空数组 / null', async () => {
    openMock.mockResolvedValue(null)
    expect(await pickFiles({ multiple: true })).toEqual([])
    expect(await pickFile({})).toBeNull()
    expect(invokeMock).not.toHaveBeenCalled()
  })
})
