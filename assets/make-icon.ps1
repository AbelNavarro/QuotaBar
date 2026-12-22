# Render each Windows icon size from the same vector geometry.
Add-Type -AssemblyName System.Drawing
$sizes = 16,20,24,32,40,48,64,96,128,256
$images = @()
foreach($size in $sizes) {
    $bmp = [Drawing.Bitmap]::new($size,$size)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'Half'
    $g.ScaleTransform($size/256.0,$size/256.0)
    $p = [Drawing.Drawing2D.GraphicsPath]::new()
    $p.AddArc(4,4,112,112,180,90)
    $p.AddArc(140,4,112,112,270,90)
    $p.AddArc(140,140,112,112,0,90)
    $p.AddArc(4,140,112,112,90,90)
    $p.CloseFigure()
    $bg = [Drawing.Drawing2D.LinearGradientBrush]::new([Drawing.Rectangle]::new(0,0,256,256),[Drawing.Color]::FromArgb(43,54,102),[Drawing.Color]::FromArgb(12,18,41),60.0)
    $g.FillPath($bg,$p)
    $pen = [Drawing.Pen]::new([Drawing.Color]::FromArgb(233,246,255),22)
    $pen.StartCap = $pen.EndCap = 'Round'
    $g.DrawEllipse($pen,43,41,160,160)
    $g.DrawLine($pen,173,171,211,211)
    $pen.Width = 19
    $pen.Color = [Drawing.Color]::FromArgb(95,227,201)
    $g.DrawLine($pen,90,127,90,145)
    $g.DrawLine($pen,123,106,123,145)
    $pen.Color = [Drawing.Color]::FromArgb(145,166,255)
    $g.DrawLine($pen,156,88,156,145)
    $stream = [IO.MemoryStream]::new()
    $bmp.Save($stream,[Drawing.Imaging.ImageFormat]::Png)
    $images += ,$stream.ToArray()
    $stream.Dispose(); $pen.Dispose(); $bg.Dispose(); $p.Dispose(); $g.Dispose(); $bmp.Dispose()
}
$writer = [IO.BinaryWriter]::new([IO.File]::Create("$PSScriptRoot/quotabar.ico"))
try {
    $writer.Write([uint16]0); $writer.Write([uint16]1); $writer.Write([uint16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    for($i=0;$i -lt $sizes.Count;$i++){
        $n = [byte]($sizes[$i] % 256)
        $writer.Write([byte[]]@($n,$n,0,0))
        $writer.Write([uint16]1); $writer.Write([uint16]32)
        $writer.Write([int]$images[$i].Length); $writer.Write([int]$offset)
        $offset += $images[$i].Length
    }
    foreach($bytes in $images){$writer.Write([byte[]]$bytes)}
} finally { $writer.Dispose() }
