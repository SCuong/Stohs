param(
    [string]$OutputPath = (Join-Path $PSScriptRoot '..\artifacts\tests\http-upload\request-body.bin'),
    [int]$Port = 8099
)

$ErrorActionPreference = 'Stop'
$listener = [System.Net.HttpListener]::new()
$listener.Prefixes.Add("http://127.0.0.1:$Port/")
$listener.Start()
Write-Host "Listening on http://127.0.0.1:$Port/"

try {
    $context = $listener.GetContext()
    $dir = Split-Path -Parent $OutputPath
    if ($dir) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }

    $memory = New-Object System.IO.MemoryStream
    $context.Request.InputStream.CopyTo($memory)
    [System.IO.File]::WriteAllBytes($OutputPath, $memory.ToArray())

    $headers = @{
        method = $context.Request.HttpMethod
        contentType = $context.Request.ContentType
        contentLength = $context.Request.ContentLength64
        path = $context.Request.Url.AbsolutePath
    }
    $headers | ConvertTo-Json | Set-Content (Join-Path $dir 'request-meta.json') -Encoding UTF8

    $responseJson = '{"url":"http://127.0.0.1:' + $Port + '/files/uploaded.bin"}'
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($responseJson)
    $context.Response.StatusCode = 200
    $context.Response.ContentType = 'application/json'
    $context.Response.ContentLength64 = $bytes.Length
    $context.Response.OutputStream.Write($bytes, 0, $bytes.Length)
    $context.Response.Close()
    Write-Host "Upload request received and response sent."
}
finally {
    $listener.Stop()
    $listener.Close()
}
