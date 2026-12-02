import { describe, it, expect, vi, beforeEach } from 'vitest'

const invokeMock = vi.fn()
const saveMock = vi.fn()

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}))
vi.mock('@tauri-apps/plugin-dialog', () => ({
  save: (...args: unknown[]) => saveMock(...args),
}))

import { androidExportPath, baseName, exportWithSaveDialog } from '../composables/exportFile'

describe('导出封装：桌面走另存为', () => {
  beforeEach(() => {
    invokeMock.mockReset()
    saveMock.mockReset()
  })

  it('用户选了路径：写到该路径并返回 saved', async () => {
    saveMock.mockResolvedValue('C:/out/报销单.xlsx')
    const outputs: string[] = []
    const outcome = await exportWithSaveDialog({
      fileName: '报销单.xlsx',
      filters: [{ name: 'Excel', extensions: ['xlsx'] }],
      run: async (outputPath) => { outputs.push(outputPath) },
    }, false)

    expect(outcome).toBe('saved')
    expect(outputs).toEqual(['C:/out/报销单.xlsx'])
    expect(saveMock).toHaveBeenCalledWith({
      defaultPath: '报销单.xlsx',
      filters: [{ name: 'Excel', extensions: ['xlsx'] }],
    })
    // 桌面不碰任何 Android 命令（导出目录 / 发布）
    expect(invokeMock).not.toHaveBeenCalled()
  })

  it('用户取消：不生成文件，返回 cancelled', async () => {
    saveMock.mockResolvedValue(null)
    const run = vi.fn()
    const outcome = await exportWithSaveDialog({ fileName: 'a.pdf', run }, false)

    expect(outcome).toBe('cancelled')
    expect(run).not.toHaveBeenCalled()
    expect(invokeMock).not.toHaveBeenCalled()
  })
})

describe('导出封装：Android 走 get_export_dir + 发布', () => {
  beforeEach(() => {
    invokeMock.mockReset()
    saveMock.mockReset()
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'get_export_dir') return '/data/user/0/cn.example.app/cache/exports'
      if (cmd === 'publish_output_file') return '/data/user/0/cn.example.app/cache/exports/报销单.pdf'
      throw new Error('unexpected command: ' + cmd)
    })
  })

  it('先取后端导出目录，生成后再调用 publish_output_file', async () => {
    const outputs: string[] = []
    const outcome = await exportWithSaveDialog({
      fileName: '报销单_上海_20260520-20260522.pdf',
      run: async (outputPath) => { outputs.push(outputPath) },
    }, true)

    expect(outcome).toBe('shared')
    expect(outputs).toEqual([
      '/data/user/0/cn.example.app/cache/exports/报销单_上海_20260520-20260522.pdf',
    ])
    expect(invokeMock.mock.calls.map(c => c[0])).toEqual(['get_export_dir', 'publish_output_file'])
    expect(invokeMock).toHaveBeenLastCalledWith('publish_output_file', {
      localPath: '/data/user/0/cn.example.app/cache/exports/报销单_上海_20260520-20260522.pdf',
      suggestedName: '报销单_上海_20260520-20260522.pdf',
    })
    // Android 没有另存为对话框
    expect(saveMock).not.toHaveBeenCalled()
  })

  it('生成失败时不发布，错误向上抛给调用方 toast', async () => {
    const run = vi.fn().mockRejectedValue(new Error('磁盘已满'))
    await expect(exportWithSaveDialog({ fileName: 'a.xlsx', run }, true)).rejects.toThrow('磁盘已满')
    expect(invokeMock.mock.calls.map(c => c[0])).toEqual(['get_export_dir'])
  })
})

describe('导出路径工具', () => {
  it('导出目录末尾的分隔符不会拼出双斜杠', () => {
    expect(androidExportPath('/data/user/0/app/cache/exports/', 'a.pdf'))
      .toBe('/data/user/0/app/cache/exports/a.pdf')
    expect(androidExportPath('/data/user/0/app/cache/exports', 'a.pdf'))
      .toBe('/data/user/0/app/cache/exports/a.pdf')
  })

  it('baseName 兼容 Windows 反斜杠与 Android 正斜杠', () => {
    expect(baseName('C:\\out\\报销单.xlsx')).toBe('报销单.xlsx')
    expect(baseName('/data/user/0/app/cache/exports/报销单.xlsx')).toBe('报销单.xlsx')
  })
})
