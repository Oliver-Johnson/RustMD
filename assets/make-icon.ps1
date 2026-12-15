# Draws RustMD's icon: an orange rounded square with the white Markdown mark ("M" and a down
# arrow; the mark's design is public domain, CC0). Writes rustmd.ico (all the sizes Windows
# uses, as PNGs) and icon-64.png (for the window's title bar and taskbar button).
# Run from anywhere: .\assets\make-icon.ps1
Add-Type -AssemblyName System.Drawing
$here = $PSScriptRoot

# The Markdown mark's shapes, in its own 208 x 128 coordinate space.
$m = @(30,98, 30,30, 50,30, 70,55, 90,30, 110,30, 110,98, 90,98, 90,59, 70,84, 50,59, 50,98)
$arrow = @(155,98, 125,65, 145,65, 145,30, 165,30, 165,65, 185,65)

function Draw-Icon([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'; $g.PixelOffsetMode = 'HighQuality'; $g.Clear([System.Drawing.Color]::Transparent)

    # Background: small sizes use the whole square so the mark stays readable.
    $margin = if ($size -le 24) { 0 } else { $size * 0.04 }
    $side = $size - 2 * $margin
    $r = $side * 0.2
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $path.AddArc($margin, $margin, 2 * $r, 2 * $r, 180, 90)
    $path.AddArc($margin + $side - 2 * $r, $margin, 2 * $r, 2 * $r, 270, 90)
    $path.AddArc($margin + $side - 2 * $r, $margin + $side - 2 * $r, 2 * $r, 2 * $r, 0, 90)
    $path.AddArc($margin, $margin + $side - 2 * $r, 2 * $r, 2 * $r, 90, 90)
    $path.CloseFigure()
    $top = [System.Drawing.Color]::FromArgb(255, 0xF0, 0x6A, 0x35)
    $bottom = [System.Drawing.Color]::FromArgb(255, 0xC9, 0x42, 0x1C)
    $brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush (New-Object System.Drawing.RectangleF 0, 0, $size, $size), $top, $bottom, 90.0
    $g.FillPath($brush, $path)

    # The mark, centred, filling most of the width (more of it at small sizes).
    $fill = if ($size -le 24) { 0.98 } elseif ($size -le 48) { 0.9 } else { 0.84 }
    $scale = $side * $fill / (185 - 25)
    $ox = $size / 2 - (25 + 185) / 2 * $scale
    $oy = $size / 2 - (30 + 98) / 2 * $scale
    $white = [System.Drawing.Brushes]::White
    foreach ($shape in @($m, $arrow)) {
        $points = for ($i = 0; $i -lt $shape.Count; $i += 2) {
            New-Object System.Drawing.PointF ($ox + $shape[$i] * $scale), ($oy + $shape[$i + 1] * $scale)
        }
        $g.FillPolygon($white, [System.Drawing.PointF[]]$points)
    }
    $g.Dispose()
    $bmp
}

function Png-Bytes($bmp) {
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    , $ms.ToArray()
}

# The classic icon image format (what every Windows tool reads): a BITMAPINFOHEADER, 32-bit
# BGRA rows from the bottom up, then a 1-bit transparency mask (all clear: alpha does the work).
function Dib-Bytes($bmp) {
    $s = $bmp.Width
    $ms = New-Object System.IO.MemoryStream
    $w = New-Object System.IO.BinaryWriter $ms
    $w.Write([uint32]40); $w.Write([int32]$s); $w.Write([int32](2 * $s))
    $w.Write([uint16]1); $w.Write([uint16]32); $w.Write([uint32]0)
    $w.Write([uint32]0); $w.Write([int32]0); $w.Write([int32]0); $w.Write([uint32]0); $w.Write([uint32]0)
    for ($y = $s - 1; $y -ge 0; $y--) {
        for ($x = 0; $x -lt $s; $x++) {
            $c = $bmp.GetPixel($x, $y)
            $w.Write([byte]$c.B); $w.Write([byte]$c.G); $w.Write([byte]$c.R); $w.Write([byte]$c.A)
        }
    }
    $maskRow = [math]::Ceiling($s / 32) * 4
    $w.Write((New-Object byte[] ($maskRow * $s)))
    $w.Flush()
    , $ms.ToArray()
}

$sizes = 16, 20, 24, 32, 40, 48, 64, 256
$bitmaps = foreach ($s in $sizes) { Draw-Icon $s }
# PNG only for the 256 px image, as Windows' own icons do.
$images = for ($i = 0; $i -lt $sizes.Count; $i++) {
    if ($sizes[$i] -eq 256) { , (Png-Bytes $bitmaps[$i]) } else { , (Dib-Bytes $bitmaps[$i]) }
}

# .ico: a 6-byte header, a 16-byte entry per image, then the image data.
$out = New-Object System.IO.MemoryStream
$w = New-Object System.IO.BinaryWriter $out
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $s = $sizes[$i]; $len = $images[$i].Length
    $w.Write([byte]($s % 256)); $w.Write([byte]($s % 256))   # 256 is written as 0
    $w.Write([byte]0); $w.Write([byte]0)                     # no palette
    $w.Write([uint16]1); $w.Write([uint16]32)                # planes, bits per pixel
    $w.Write([uint32]$len); $w.Write([uint32]$offset)
    $offset += $len
}
foreach ($img in $images) { $w.Write($img) }
$w.Flush()
[IO.File]::WriteAllBytes((Join-Path $here 'rustmd.ico'), $out.ToArray())
[IO.File]::WriteAllBytes((Join-Path $here 'icon-64.png'), (Png-Bytes $bitmaps[$sizes.IndexOf(64)]))
foreach ($b in $bitmaps) { $b.Dispose() }
"Wrote rustmd.ico ({0:N1} KB) and icon-64.png" -f ($out.Length / 1KB)
