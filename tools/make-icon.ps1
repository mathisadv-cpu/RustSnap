# Génère assets/rustsnap.ico (PNG 16 à 256 px empaquetés dans un .ico).
Add-Type -AssemblyName System.Drawing
$out = Join-Path $PSScriptRoot '..\assets\rustsnap.ico'
$sizes = 16, 20, 24, 32, 48, 64, 128, 256
$images = foreach ($n in $sizes) {
    $bmp = New-Object System.Drawing.Bitmap $n, $n
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $g.ScaleTransform($n / 64, $n / 64)
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $path.AddArc(1, 1, 28, 28, 180, 90); $path.AddArc(35, 1, 28, 28, 270, 90)
    $path.AddArc(35, 35, 28, 28, 0, 90); $path.AddArc(1, 35, 28, 28, 90, 90); $path.CloseFigure()
    $fill = New-Object System.Drawing.Drawing2D.LinearGradientBrush (New-Object System.Drawing.PointF 0, 0), (New-Object System.Drawing.PointF 0, 64), ([System.Drawing.Color]::FromArgb(233, 104, 48)), ([System.Drawing.Color]::FromArgb(166, 52, 16))
    $g.FillPath($fill, $path)
    $w = if ($n -le 24) { 7 } else { 5.5 }
    $pen = New-Object System.Drawing.Pen ([System.Drawing.Color]::White), $w
    $pen.StartCap = 'Round'; $pen.EndCap = 'Round'; $pen.LineJoin = 'Round'
    foreach ($c in @(@(15, 1, 15, 1), @(49, -1, 15, 1), @(15, 1, 49, -1), @(49, -1, 49, -1))) {
        $x, $dx, $y, $dy = $c
        $pts = [System.Drawing.PointF[]]@(
            (New-Object System.Drawing.PointF ($x + 10 * $dx), $y),
            (New-Object System.Drawing.PointF $x, $y),
            (New-Object System.Drawing.PointF $x, ($y + 10 * $dy)))
        $g.DrawLines($pen, $pts)
    }
    $g.FillEllipse([System.Drawing.Brushes]::White, 24, 24, 16, 16)
    $g.Dispose()
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    , $ms.ToArray()
}
$bw = New-Object System.IO.BinaryWriter ([System.IO.File]::Create($out))
$bw.Write([uint16]0); $bw.Write([uint16]1); $bw.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $d = [byte]($sizes[$i] % 256)
    $bw.Write($d); $bw.Write($d); $bw.Write([uint16]0)
    $bw.Write([uint16]1); $bw.Write([uint16]32)
    $bw.Write([uint32]$images[$i].Length); $bw.Write([uint32]$offset)
    $offset += $images[$i].Length
}
foreach ($img in $images) { $bw.Write([byte[]]$img) }
$bw.Close()
