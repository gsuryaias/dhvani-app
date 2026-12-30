#!/usr/bin/perl
# private-scan.pl <folder>: reads NUL-separated file names on stdin and prints
# "<kind>: <file>:<line>" for everything that must not be committed. It never
# prints what it found, so its output can be pasted.
# The patterns are written so that they do not match their own source.
#
# SCAN_PACKAGE=1 is for scripts/package-mac.sh, which looks at what it is about to hand out. There third-party/ is
# the libraries as they were published: only what belongs to this Mac and its owner is looked for in it. Outside
# it, only licence and credit texts may hold an e-mail address, only the kinds of files listed below may be there,
# and a text must be plain text. There the names of the files are searched too, a link is a finding, and what was
# found never appears, in a name either.
use strict;
use warnings;

my $root = shift or die "usage: private-scan.pl <folder> < names\n";
my @own;
push @own, [ 'signing identity of this Mac', quotemeta $ENV{DHVANI_SIGN_ID} ]
    if length($ENV{DHVANI_SIGN_ID} // '') >= 8;
push @own, [ 'release signing identity of this Mac', quotemeta $ENV{DHVANI_RELEASE_SIGN_ID} ]
    if length($ENV{DHVANI_RELEASE_SIGN_ID} // '') >= 8;
push @own, [ 'git e-mail address of this Mac', quotemeta $ENV{SCAN_GIT_EMAIL} ]
    if length($ENV{SCAN_GIT_EMAIL} // '') >= 6;
push @own, [ 'account name of this Mac', '(?<![A-Za-z0-9])' . quotemeta($ENV{SCAN_USER}) . '(?![A-Za-z0-9])' ]
    if length($ENV{SCAN_USER} // '') >= 5 && $ENV{SCAN_USER} !~ /^(?:admin|runner|build|dhvani|guest)$/i;
push @own, [ 'home folder of this Mac', quotemeta($ENV{SCAN_HOME}) . '(?![A-Za-z0-9_])' ]
    if length($ENV{SCAN_HOME} // '') >= 6;
push @own, [ 'git user name of this Mac', '(?<![A-Za-z0-9])' . quotemeta($ENV{SCAN_GIT_NAME}) . '(?![A-Za-z0-9])' ]
    if length($ENV{SCAN_GIT_NAME} // '') >= 4;
# The computer's names, one a line. A name that says only what kind of Mac it is would be found everywhere.
for my $host (split /\n/, $ENV{SCAN_HOSTS} // '') {
    next if length($host) < 4 || $host =~ /^(?:mac|imac|mac ?book(?: ?air| ?pro)?|mac[ -]?mini|localhost)$/i;
    push @own, [ 'name of this computer', '(?<![A-Za-z0-9])' . quotemeta($host) . '(?![A-Za-z0-9])' ];
}
my $package = $ENV{SCAN_PACKAGE};

# The kinds of files a package may hold, outside third-party/: those the repository holds today. A key, an archive
# or a copy of a settings file is none of them. Add a kind here when the repository gets one.
my $text_kind = qr{(?:\.(?:rs|sh|toml|html|pl|tsv|md|txt|py|plist|h|swift|ps1|manifest|lock|json|entitlements|rc|yml)
    |(?:^|/)(?:LICENSE|\.gitignore|local\.env\.example))$}x;
my $other_kind = qr{\.(?:png|bloom|icns|ico)$};

# The name the owner chose to show, from the one line that holds it. It may also begin the README's last part.
my $maker = '';
if (open my $h, '<', "$root/site/site.toml") {
    while (<$h>) { $maker = $1, last if /^maker = "([A-Za-z .'-]{1,60})"$/ }
    close $h;
}

local $/ = "\0";
my @names = <STDIN>;
chomp @names;

for my $name (@names) {
    my $path = "$root/$name";
    my $shown = $name;    # what is printed of the name
    if ($package) {
        my @in_name = grep { $name =~ /$_->[1]/i } @own;
        $shown =~ s/$_->[1]/<hidden>/ig for @own;
        print "$_->[0] in a file's name: $shown\n" for @in_name;
        if (-l $path) {    # not followed, and where it points can itself be private
            print "a link: $shown\n";
            next;
        }
    }
    next unless -f $path && !-l $path;
    if ($package && $name =~ m{^third-party/}) {
        open my $h, '<:raw', $path or die "$path: $!\n";
        local $/;
        my $all = <$h> // '';
        close $h;
        for my $own (@own) {
            print "$own->[0]: $shown\n" if $all =~ /$own->[1]/i;
        }
        next;
    }
    print "not a kind of file that is passed on: $shown\n"
        if $package && $name !~ $text_kind && $name !~ $other_kind;
    print "audio file: $shown\n" if $name =~ /\.(?:wav|aiff?|flac|mp3|m4a|caf|ogg|opus)(?:\.gz)?$/i;
    print "model file: $shown\n" if $name =~ /\.(?:tzf|onnx|tpar|bin|gguf)(?:\.gz)?$/i;
    print "local settings file: $shown\n" if $name =~ m{(?:^|/)local\.env$}i;

    open my $h, '<:raw', $path or die "$path: $!\n";
    local $/;
    my $all = <$h> // '';
    close $h;

    my $start = substr $all, 0, 12;
    print "audio content: $shown\n"
        if $start =~ /^RIFF....WAVE/s || $start =~ /^FORM....AIF[FC]/s || $start =~ /^(?:fLaC|OggS|caff|ID3)/
        || $start =~ /^.{4}ftypM4A/s;    # an empty file is shorter than that

    # NUL bytes or UTF-16 in a file that should be text: the rules below would read past what it says.
    print "not plain text: $shown\n"
        if $package && $name =~ $text_kind && ($all =~ /\x00/ || $all =~ /^(?:\xFF\xFE|\xFE\xFF)/);

    my $binary = index(substr($all, 0, 8000), "\0") >= 0;
    my $third_party = $package
        ? $name =~ m{(?:^|/)(?:LICEN[CS]E|COPYING|NOTICE|THIRD-PARTY)[^/]*$}
        : $name =~ m{^vendor/} || $name eq 'LICENSE';
    my $n = 0;
    for my $line (split /\n/, $all) {
        $n++;
        # For a package, a Linux home too: not the one-letter and "somebody" homes that tests make up, and not in
        # vendor/, where TinyASR's tests name their author's.
        print "home folder path: $shown:$n\n"
            if $line =~ m{/[U]sers/(?!Shared\b)[A-Za-z0-9_]}i
            || $line =~ m{[A-Za-z]:\\{1,2}[U]sers\\{1,2}[A-Za-z0-9_]}i
            || $package && $name !~ m{^vendor/}
            && $line =~ m{/[h]ome/(?!(?:[a-z0-9_]|somebody|someone)/)[a-z0-9_][a-z0-9_.-]*/}i;
        print "signing identity: $shown:$n\n"
            if $line =~ /(?:Apple [D]evelopment|Apple [D]istribution|Developer ID (?:Application|Installer)|Mac [D]eveloper): [^"\n]*\([A-Z0-9]{10}\)/
            || $line =~ /(?:SIGN_ID|codesign\b.*(?:--sign|\s-s))[ =:]+["']?[0-9A-Fa-f]{40}\b/;
        my $rest = $line;
        $rest =~ s/^maker = "[A-Za-z .'-]{1,60}"$// if $name eq 'site/site.toml';
        $rest =~ s/^I am \Q$maker\E,// if $maker ne '' && $name eq 'README.md';
        for my $own (@own) {
            print "$own->[0]: $shown:$n\n" if $rest =~ /$own->[1]/i;
        }
        next if $binary || $third_party;
        while ($line =~ /([A-Za-z0-9._%+-]+)@((?:[A-Za-z0-9-]+\.)+([A-Za-z]{2,}))\b/g) {
            my ($who, $domain, $end) = ($1, lc $2, lc $3);
            next if $end =~ /^(?:png|jpe?g|gif|svg|webp|pdf|icns|ico)$/;    # icon@2x.png
            next if $domain =~ /^(?:.+\.)?example\.(?:com|org|net)$/;
            next if lc($who) eq 'noreply' && $domain eq 'anthropic.com';    # commit credit line
            print "e-mail address: $shown:$n\n";
        }
    }
}
