#!/usr/bin/perl
# blue.pl <file.bmp>: how many pixels are plainly blue, looking at every other row.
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

my $blue = 0;
for (my $y = 0; $y < $height; $y += 2) {
    my @p = unpack 'C*', substr($bmp, $start + $y * $row, $width * $step);
    for (my $i = 0; $i < @p; $i += $step) {
        my ($b, $g, $r) = @p[$i, $i + 1, $i + 2];
        $blue++ if $b > $r + 24 && $b > $g + 8;
    }
}
print "$blue\n";
