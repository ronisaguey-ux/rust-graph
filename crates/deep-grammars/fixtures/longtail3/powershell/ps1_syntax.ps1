# Syntax the corpus writes that the first grammar did not read.

function Test-Block
{
    [CmdletBinding()]
    param(
        [string[]]$Path,
        [switch]$Quiet = $false,
        [int]$Count = -1
    )

    $items = [ordered]@{}
    $xml = [xml](Get-Content -Raw $Path[0])

    if (-not $Quiet -and
        $Count -gt 0)
    {
        Write-Host "items: $($items.Count)"
    }
    elseif ($Count -EQ 0) { Write-Host "none" }
    else
    {
        Write-Host "many"
    }

    foreach ($item in $items.Keys)
    {
        $items[$item] = , @($item)
    }

    $result = $xml.SelectNodes("//node") | ForEach-Object {
        $_.Name
    }
    return $result
}

function Test-Section
{
    begin { $state = @() }
    process
    {
        $state += $_
    }
    end { $state }
}

$list = [System.Collections.Generic.List[string]]::new()
$null = $list.Add("a")
$node."test-results" = $value
$node.$key = -1
