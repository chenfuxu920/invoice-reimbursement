import { describe, it, expect } from 'vitest'
import { bytesToBase64, uaIsAndroid, uaIsMobile } from '../composables/platform'

describe('平台判定：Android 移植', () => {
  it('Android UA 为真，桌面 UA 为假', () => {
    expect(uaIsAndroid('Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36')).toBe(true)
    expect(uaIsAndroid('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36')).toBe(false)
    expect(uaIsAndroid('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)')).toBe(false)
  })

  it('移动端判定包含 iOS，桌面为假', () => {
    expect(uaIsMobile('Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)')).toBe(true)
    expect(uaIsMobile('Mozilla/5.0 (Linux; Android 13) AppleWebKit/537.36')).toBe(true)
    expect(uaIsMobile('Mozilla/5.0 (X11; Linux x86_64)')).toBe(false)
  })
})

describe('字节通道：base64 编码', () => {
  it('小文件的 base64 与标准编码一致（%PDF）', () => {
    expect(bytesToBase64(new Uint8Array([0x25, 0x50, 0x44, 0x46]))).toBe('JVBERg==')
  })

  it('空文件编码为空串', () => {
    expect(bytesToBase64(new Uint8Array(0))).toBe('')
  })

  it('超过分段大小的数据不爆栈，且能解码回原文', () => {
    // 200KB：远超单次 String.fromCharCode 的安全参数上限，覆盖分块拼接分支
    const n = 200_000
    const bytes = new Uint8Array(n)
    for (let i = 0; i < n; i++) bytes[i] = i % 256

    const b64 = bytesToBase64(bytes)

    expect(b64.length).toBe(Math.ceil(n / 3) * 4)
    const back = Uint8Array.from(atob(b64), c => c.charCodeAt(0))
    expect(back.length).toBe(n)
    expect(back[0]).toBe(0)
    expect(back[255]).toBe(255)
    expect(back[n - 1]).toBe((n - 1) % 256)
  })
})
