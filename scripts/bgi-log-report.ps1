# 跑一次 BGI 日志日报（供自动化任务/手动调用）。
#
# 只读：生成日报，**不删除任何日志**。旧脚本「>20MB 自动删除」的默认行为没有移植。
# 输出：stdout 一行结果 JSON。
#
# 用法：
#   .\scripts\bgi-log-report.ps1                  # 昨天
#   .\scripts\bgi-log-report.ps1 report latest    # 最新一份日志
#   .\scripts\bgi-log-report.ps1 report 20261023  # 指定日期
#   .\scripts\bgi-log-report.ps1 checkLogs        # 日志体检（只列清单）
param([Parameter(ValueFromRemainingArguments = $true)][string[]]$Rest)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

$exe = Join-Path $root 'target\release\toolbox.exe'
if (-not (Test-Path $exe)) {
    $exe = Join-Path $root 'target\debug\toolbox.exe'
}
if (-not (Test-Path $exe)) {
    Write-Error "找不到 toolbox.exe，先构建： .\scripts\build.ps1 build -p toolbox-cli"
    exit 4
}

$action = 'report'
$extra = @()
if ($Rest.Count -ge 1) {
    if ($Rest[0] -in @('report', 'checkLogs')) {
        $action = $Rest[0]
        # 只有 1 个参数时不能写 $Rest[1..0]：PowerShell 的 1..0 是降序，会重复同一个参数
        if ($Rest.Count -ge 2) {
            $extra = $Rest[1..($Rest.Count - 1)]
        }
    } else {
        $extra = $Rest
    }
}

# 第二个位置参数当作 date 传进 --args
if ($action -eq 'report' -and $extra.Count -ge 1) {
    $date = $extra[0]
    $json = '{"date":"' + $date + '"}'
    & $exe plugin run bgi-log report --args $json
    exit $LASTEXITCODE
}

& $exe plugin run bgi-log $action @extra
exit $LASTEXITCODE