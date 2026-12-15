param([int]$Code = 2)

switch ($Code) {
    1 { Write-Output 'one' }
    2 { Write-Output 'two' }
    default { Write-Output 'other' }
}

try {
    Write-Output 'start'
} catch {
    Write-Error $_
} finally {
    Write-Output 'done'
}
