import { describe, it, expect, vi, beforeEach } from 'vitest'

const invokeMock = vi.fn()
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}))

import { stageFile, stageFiles } from '../composables/platform'

/// Android 输入通道：File → arrayBuffer → base64 → stage_input_file_bytes
describe('Android 输入字节通道（stage_input_file_bytes）', () => {
  beforeEach(() => invokeMock.mockReset())

  it('把 File 的文件名与 base64 字节交给后端，返回后端可读的真实路径', async () => {
    invokeMock.mockResolvedValue('/data/user/0/cn.example.app/cache/imports/uuid_发票.pdf')
    const file = new File([new Uint8Array([0x25, 0x50, 0x44, 0x46])], '发票.pdf')

    const real = await stageFile(file)

    expect(real).toBe('/data/user/0/cn.example.app/cache/imports/uuid_发票.pdf')
    expect(invokeMock).toHaveBeenCalledTimes(1)
    expect(invokeMock).toHaveBeenCalledWith('stage_input_file_bytes', {
      name: '发票.pdf',
      dataBase64: 'JVBERg==',
    })
  })

  it('批量按顺序逐个物化，顺序与输入一致（不同时把多个大文件塞进内存）', async () => {
    invokeMock
      .mockResolvedValueOnce('/cache/imports/1_a.pdf')
      .mockResolvedValueOnce('/cache/imports/2_b.xlsx')
    const files = [
      new File([new Uint8Array([1])], 'a.pdf'),
      new File([new Uint8Array([2])], 'b.xlsx'),
    ]

    const out = await stageFiles(files)

    expect(out).toEqual(['/cache/imports/1_a.pdf', '/cache/imports/2_b.xlsx'])
    expect(invokeMock.mock.calls.map(c => (c[1] as { name: string }).name)).toEqual(['a.pdf', 'b.xlsx'])
  })
})
