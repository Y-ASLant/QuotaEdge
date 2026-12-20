$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$out=[IO.File]::Create("$PSScriptRoot/art/poses.bin")
$fmt=[Drawing.Imaging.PixelFormat]::Format32bppPArgb
$tile=[Drawing.Bitmap]::new(192,136,$fmt)
$g=[Drawing.Graphics]::FromImage($tile)
$g.InterpolationMode='HighQualityBicubic'
$g.PixelOffsetMode='HighQuality'
$rect=[Drawing.Rectangle]::new(0,0,192,136)
$bytes=[byte[]]::new(192*136*4)
foreach($i in 0..2){
$s=[Drawing.Bitmap]::new("$PSScriptRoot/art/new$i.png")
$xs=@(0,296,592,887,1183,1479,$s.Width)
$ys=@(@(0,223,446,668,$s.Height),@(0,226,444,662,$s.Height),@(0,227,451,666,$s.Height))[$i]
foreach($r in 0..3){foreach($c in 0..5){
$g.Clear([Drawing.Color]::Transparent)
$x=$xs[$c];$y=$ys[$r]
$sw=$xs[$c+1]-$x;$sh=$ys[$r+1]-$y
$scale=[Math]::Min(190.0/$sw,129.0/$sh)
$dw=[int]($sw*$scale);$dh=[int]($sh*$scale)
$g.DrawImage($s,[Drawing.Rectangle]::new((192-$dw)/2,(136-$dh),$dw,$dh),$x,$y,$sw,$sh,[Drawing.GraphicsUnit]::Pixel)
$l=$tile.LockBits($rect,'ReadOnly',$fmt)
[Runtime.InteropServices.Marshal]::Copy($l.Scan0,$bytes,0,$bytes.Length)
$tile.UnlockBits($l)
$out.Write($bytes,0,$bytes.Length)
}}
$s.Dispose()
}
$out.Dispose();$g.Dispose();$tile.Dispose()
