Add-Type -AssemblyName System.Drawing
$outDir = "e:\DevFiles\poolb-mail\apps\desktop\src-tauri\icons"
New-Item -ItemType Directory -Force $outDir | Out-Null

function New-PoolbIcon([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $g.Clear([System.Drawing.Color]::Transparent)
    $s = [single]$size

    # Rounded-square background: deep blue -> violet diagonal gradient
    $r = $s * 0.22
    $pad = $s * 0.04
    $rect = New-Object System.Drawing.RectangleF $pad, $pad, ($s - 2 * $pad), ($s - 2 * $pad)
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = $r * 2
    $path.AddArc($rect.X, $rect.Y, $d, $d, 180, 90)
    $path.AddArc($rect.Right - $d, $rect.Y, $d, $d, 270, 90)
    $path.AddArc($rect.Right - $d, $rect.Bottom - $d, $d, $d, 0, 90)
    $path.AddArc($rect.X, $rect.Bottom - $d, $d, $d, 90, 90)
    $path.CloseFigure()
    $c1 = [System.Drawing.Color]::FromArgb(255, 26, 42, 120)
    $c2 = [System.Drawing.Color]::FromArgb(255, 124, 58, 237)
    $grad = New-Object System.Drawing.Drawing2D.LinearGradientBrush $rect, $c1, $c2, 45.0
    $g.FillPath($grad, $path)

    # Envelope body
    $ex = $s * 0.22; $ey = $s * 0.31; $ew = $s * 0.56; $eh = $s * 0.40
    $er = $s * 0.05
    $ep = New-Object System.Drawing.Drawing2D.GraphicsPath
    $ed = $er * 2
    $ep.AddArc($ex, $ey, $ed, $ed, 180, 90)
    $ep.AddArc($ex + $ew - $ed, $ey, $ed, $ed, 270, 90)
    $ep.AddArc($ex + $ew - $ed, $ey + $eh - $ed, $ed, $ed, 0, 90)
    $ep.AddArc($ex, $ey + $eh - $ed, $ed, $ed, 90, 90)
    $ep.CloseFigure()
    $white = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(245, 255, 255, 255))
    $g.FillPath($white, $ep)

    # Envelope flap: a smooth wave from corner to corner via the centre
    $penW = [Math]::Max(1.0, $s * 0.035)
    $pen = New-Object System.Drawing.Pen ([System.Drawing.Color]::FromArgb(255, 79, 70, 229)), $penW
    $pen.StartCap = 'Round'; $pen.EndCap = 'Round'; $pen.LineJoin = 'Round'
    $p1 = New-Object System.Drawing.PointF ($ex + $s * 0.03), ($ey + $s * 0.05)
    $p2 = New-Object System.Drawing.PointF ($ex + $ew * 0.35), ($ey + $eh * 0.62)
    $p3 = New-Object System.Drawing.PointF ($ex + $ew * 0.65), ($ey + $eh * 0.38)
    $p4 = New-Object System.Drawing.PointF ($ex + $ew - $s * 0.03), ($ey + $eh - $s * 0.05)
    $pts = [System.Drawing.PointF[]]@($p1, $p2, $p3, $p4)
    $g.DrawCurve($pen, $pts, 0.6)

    $g.Dispose()
    return $bmp
}

function Save-Png($bmp, [string]$path) { $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png) }

$sizes = 16, 24, 32, 48, 64, 128, 256, 512
$pngBytes = @{}
foreach ($sz in $sizes) {
    $b = New-PoolbIcon $sz
    $tmp = Join-Path $env:TEMP "poolb-icon-$sz.png"
    Save-Png $b $tmp
    $pngBytes[$sz] = [System.IO.File]::ReadAllBytes($tmp)
    Remove-Item $tmp
    $b.Dispose()
}
[System.IO.File]::WriteAllBytes((Join-Path $outDir "32x32.png"), $pngBytes[32])
[System.IO.File]::WriteAllBytes((Join-Path $outDir "128x128.png"), $pngBytes[128])
[System.IO.File]::WriteAllBytes((Join-Path $outDir "128x128@2x.png"), $pngBytes[256])
[System.IO.File]::WriteAllBytes((Join-Path $outDir "icon.png"), $pngBytes[512])

# Multi-size PNG-embedded ICO
$icoSizes = 16, 24, 32, 48, 64, 128, 256
$ms = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter $ms
$bw.Write([uint16]0); $bw.Write([uint16]1); $bw.Write([uint16]$icoSizes.Count)
$offset = 6 + 16 * $icoSizes.Count
foreach ($sz in $icoSizes) {
    $len = $pngBytes[$sz].Length
    $dim = if ($sz -ge 256) { 0 } else { $sz }
    $bw.Write([byte]$dim); $bw.Write([byte]$dim); $bw.Write([byte]0); $bw.Write([byte]0)
    $bw.Write([uint16]1); $bw.Write([uint16]32)
    $bw.Write([uint32]$len); $bw.Write([uint32]$offset)
    $offset += $len
}
foreach ($sz in $icoSizes) { $bw.Write($pngBytes[$sz]) }
$bw.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $outDir "icon.ico"), $ms.ToArray())
Get-ChildItem $outDir | Select-Object Name, Length
