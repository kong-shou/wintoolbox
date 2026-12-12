# 跑一次 BGI 每日收获（供自动化任务/手动调用）。
#
# 优先用 release 版的 toolbox.exe，没有就退回 debug 版。
# 输出：stdout 一行结果 JSON；失败时非 0 退出。
#
# 用法：
#   .\scripts\bgi-harvest.ps1                 # 增量统计（出报告）
#   .\scripts\bgi-harvest.ps1 scan            # 只预览，不写任何东西
#   .\scripts\bgi-harvest.ps1 run --args '{"date":"20261024"}'
#
# 注意：本文件必须存成 UTF-8 **带 BOM**。Windows PowerShell 5.1 读不带 BOM 的
# UTF-8 脚本会按 ANSI 解码，中文注释会串行、把代码吃掉（实测踩到）。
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

# 第一个参数若是动作名就当作动作，其余透传（默认 run）
$action = 'run'
$extra = @()
if ($Rest.Count -ge 1) {
    if ($Rest[0] -in @('run', 'scan', 'listLogs')) {
        $action = $Rest[0]
        # 只有 1 个参数时不能写 $Rest[1..0]：PowerShell 的 1..0 是降序，会重复同一个参数
        if ($Rest.Count -ge 2) {
            $extra = $Rest[1..($Rest.Count - 1)]
        }
    } else {
        $extra = $Rest
    }
}

& $exe plugin run bgi-harvest $action @extra
exit $LASTEXITCODE