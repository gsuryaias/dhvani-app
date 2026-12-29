#!/usr/bin/perl
# dark.pl <file.bmp>: width and height of the box around every dark pixel, in pixels. A pixel is laid on white
# first, because a see-through shadow is dark in colour; dark is then a luma below 128.
use strict;
use warnings;

my $file = shift or die "which file?\n";
open my $in, '<:raw', $file or die "cannot open: $!\n";
local $/;
my $bmp = <$in>;
die "not a BMP\n" unless substr($bmp, 0, 2) eq 'BM';
my $start = unpack 'V', substr($bmp, 10, 4);
my ($width, $height) = unpack 'l< l<', substr($bmp, 18, 8);
my $bits = unpack 'v', substr($bmp, 28, 2);
die "$bits bits a pixel\n" unless $bits == 24 || $bits == 32;
$height = abs $height;
my $step = $bits / 8;
my $row = int(($width * $step + 3) / 4) * 4;
die "cut short\n" if $start + $row * $height > length $bmp;

my ($left, $right, $top, $bottom);
for my $y (0 .. $height - 1) {
    my @p = unpack 'C*', substr($bmp, $start + $y * $row, $width * $step);
    for my $x (0 .. $width - 1) {
        # sips writes blue, green, red and then alpha.
        my ($b, $g, $r) = @p[$x * $step, $x * $step + 1, $x * $step + 2];
        my $alpha = $step == 4 ? $p[$x * $step + 3] / 255 : 1;
        my $luma = $alpha * (0.299 * $r + 0.587 * $g + 0.114 * $b) + (1 - $alpha) * 255;
        next unless $luma < 128;
        $left = $x if !defined $left || $x < $left;
        $right = $x if !defined $right || $x > $right;
        $top = $y if !defined $top;
        $bottom = $y;
    }
}
die "nothing dark\n" unless defined $top;
print $right - $left + 1, " ", $bottom - $top + 1, "\n";
