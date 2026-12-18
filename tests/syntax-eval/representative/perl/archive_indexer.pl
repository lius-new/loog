#!/usr/bin/env perl
use v5.20;
use strict;
use warnings;
use utf8;

package Archive::Entry;
use Carp qw(croak);

sub new {
    my ($class, %args) = @_;
    croak "entry requires path" unless defined $args{path};
    my $entry = {
        path => $args{path},
        size => $args{size} // 0,
        status => $args{status} // 'ready',
        labels => $args{labels} // [],
        timestamp => $args{timestamp} // '',
    };
    return bless $entry, $class;
}

sub id {
    my ($self) = @_;
    return join(':', $self->{path}, $self->{timestamp});
}

sub is_error {
    my ($self) = @_;
    return $self->{status} =~ /\A(?:failed|corrupt)\z/;
}

sub describe {
    my ($self) = @_;
    return sprintf "%s [%s] %d bytes", $self->{path}, $self->{status}, $self->{size};
}

package Archive::Index;
use Carp qw(croak);

sub new {
    my ($class) = @_;
    return bless { entries => {}, errors => [] }, $class;
}

sub insert {
    my ($self, $entry) = @_;
    croak "invalid entry" unless $entry->isa('Archive::Entry');
    $self->{entries}{$entry->id} = $entry;
    return $entry;
}

sub load_fh {
    my ($self, $handle) = @_;
    my $line_number = 0;
    while (my $line = <$handle>) {
        $line_number += 1;
        chomp $line;
        next if $line =~ /\A\s*(?:\#|$)/;
        if ($line =~ /\A(?<timestamp>\d{4}-\d{2}-\d{2}T[0-9:]+Z)\s+
                         (?<status>[a-z]+)\s+(?<size>\d+)\s+
                         (?<path>[^\s]+)(?:\s+(?<tags>.+))?\z/x) {
            my ($timestamp, $status, $size, $path, $tags) =
                @+{qw(timestamp status size path tags)};
            $self->insert(Archive::Entry->new(
                timestamp => $timestamp, status => $status,
                size => 0 + $size, path => $path,
                labels => [ split /,/, ($tags // '') ],
            ));
        } else {
            push @{$self->{errors}}, "line $line_number: unrecognized entry";
        }
    }
    return $self;
}

sub search {
    my ($self, $predicate) = @_;
    my @matches = grep { $predicate->($_) } values %{$self->{entries}};
    return sort { $a->{timestamp} cmp $b->{timestamp} || $a->{path} cmp $b->{path} }
        @matches;
}

sub stats {
    my ($self) = @_;
    my %count;
    my $total_bytes = 0;
    for my $entry (values %{$self->{entries}}) {
        ++$count{$entry->{status}};
        $total_bytes += $entry->{size};
    }
    return { total => scalar keys %{$self->{entries}}, bytes => $total_bytes, status => \%count };
}

sub render_report {
    my ($self, $out) = @_;
    my $stats = $self->stats;
    print {$out} "Archive report — Résumé\n";
    printf {$out} "Entries: %d, bytes: %d\n", @{$stats}{qw(total bytes)};
    for my $entry ($self->search(sub { $_[0]->is_error })) {
        print {$out} $entry->describe . "\n";
    }
    if (@{$self->{errors}}) {
        print {$out} "Skipped records:\n", map { " - $_\n" } @{$self->{errors}};
    }
}

package main;

my $fixture = <<'EVENTS';
# timestamp status size path tags
2025-03-01T10:20:00Z ready 525 cache/north.log telemetry,fixture
2025-03-01T10:22:00Z corrupt 120 cache/south.log validation
2025-03-01T10:23:00Z ready 1024 cache/west.log batch,fixture
bad record
EVENTS

open my $input, '<', \$fixture or die "open fixture: $!";
my $index = Archive::Index->new->load_fh($input);
$index->render_report(\*STDOUT);
close $input;
