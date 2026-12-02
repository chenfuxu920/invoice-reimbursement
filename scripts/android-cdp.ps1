# 通过 Chrome DevTools Protocol 在 App 的 WebView 里执行 JS。
# 用途：Android 模拟器上 adb input tap 对部分元素无效（触摸事件未派发到 WebView），
# 用 CDP 的 Runtime.evaluate 直接驱动页面，完成端到端验证。
param(
    [Parameter(Mandatory = $true)][string]$Expression,
    [int]$TimeoutSec = 20
)

$ErrorActionPreference = 'Stop'

$adb = "E:\Android\SDK\platform-tools\adb.exe"
$pidStr = (& $adb shell pidof com.invoice_reimbursement.app 2>&1 | Out-String).Trim()
if (-not $pidStr) { throw "App 未运行" }
$sock = "webview_devtools_remote_$pidStr"
& $adb forward --remove-all 2>&1 | Out-Null
& $adb forward tcp:9222 "localabstract:$sock" 2>&1 | Out-Null
Start-Sleep -Milliseconds 800

$pages = Invoke-RestMethod -Uri "http://127.0.0.1:9222/json" -TimeoutSec 10
$page = $pages | Where-Object { $_.type -eq 'page' } | Select-Object -First 1
if (-not $page) { throw "找不到可调试页面" }

$ws = New-Object System.Net.WebSockets.ClientWebSocket
$ws.ConnectAsync([Uri]$page.webSocketDebuggerUrl, [Threading.CancellationToken]::None).Wait()

$payload = @{
    id     = 1
    method = "Runtime.evaluate"
    params = @{
        expression    = $Expression
        returnByValue = $true
        awaitPromise  = $true
        # 关键：让浏览器把这次 evaluate 当作有用户手势，
        # 否则 file input 的 click()（导入按钮走的就是这条路）会被拦掉。
        userGesture   = $true
    }
} | ConvertTo-Json -Compress -Depth 6

$bytes = [Text.Encoding]::UTF8.GetBytes($payload)
$sendSeg = New-Object 'System.ArraySegment[byte]' -ArgumentList @(, $bytes)
$ws.SendAsync($sendSeg, [Net.WebSockets.WebSocketMessageType]::Text, $true, [Threading.CancellationToken]::None).Wait()

$buf = New-Object byte[] 262144
$sb = New-Object Text.StringBuilder
$deadline = (Get-Date).AddSeconds($TimeoutSec)
do {
    $recvSeg = New-Object 'System.ArraySegment[byte]' -ArgumentList @(, $buf)
    $recv = $ws.ReceiveAsync($recvSeg, [Threading.CancellationToken]::None).Result
    $sb.Append([Text.Encoding]::UTF8.GetString($buf, 0, $recv.Count)) | Out-Null
} while (-not $recv.EndOfMessage -and (Get-Date) -lt $deadline)
$ws.Dispose()

$raw = $sb.ToString()
if ($env:CDP_DEBUG) { Write-Output "RAW: $raw" }
# 响应可能一次收到多条 JSON（事件消息 + 我们的响应），逐个解析挑出 id=1
$resp = $null
$depth = 0
$start = -1
for ($i = 0; $i -lt $raw.Length; $i++) {
    $ch = $raw[$i]
    if ($ch -eq '{') { if ($depth -eq 0) { $start = $i }; $depth++ }
    elseif ($ch -eq '}') {
        $depth--
        if ($depth -eq 0 -and $start -ge 0) {
            $chunk = $raw.Substring($start, $i - $start + 1)
            try {
                $obj = $chunk | ConvertFrom-Json
                if ($obj.id -eq 1) { $resp = $obj; break }
            } catch { }
            $start = -1
        }
    }
}
if (-not $resp) { Write-Output "NO_RESPONSE: $raw"; return }

if ($resp.result.exceptionDetails) {
    Write-Output "EXCEPTION: $($resp.result.exceptionDetails.text)"
    Write-Output $resp.result.exceptionDetails.exception.description
} else {
    $resp.result.result.value | ConvertTo-Json -Depth 6
}
