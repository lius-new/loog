#!/usr/bin/env perl
use v5.20;
use strict;
use warnings;
use utf8;

package Fixture::Expander;

sub new {
    my ($class, %options) = @_;
    return bless {
        values => $options{values} || {},
        filters => {},
        max_depth => $options{max_depth} // 5,
    }, $class;
}

sub register_filter {
    my ($self, $name, $handler) = @_;
    die "Expected a callback" unless ref($handler) eq 'CODE';
    $self->{filters}{$name} = $handler;
    return $self;
}

sub lookup {
    my ($self, $path) = @_;
    my $current = $self->{values};
    for my $segment (split /\./, $path) {
        return undef unless ref($current) eq 'HASH' && exists $current->{$segment};
        $current = $current->{$segment};
    }
    return $current;
}

sub expand {
    my ($self, $template, $depth) = @_;
    $depth //= 0;
    die "Template recursion exceeded" if $depth > $self->{max_depth};

    $template =~ s{
        \{\{\s*(?<path>[\w.]+)(?:\s*\|\s*(?<filter>\w+))?\s*\}\}
    }{
        my ($path, $filter) = @+{qw(path filter)};
        my $value = $self->lookup($path);
        if (!defined $value) {
            "[missing:$path]";
        } elsif (defined $filter && exists $self->{filters}{$filter}) {
            $self->{filters}{$filter}->($value);
        } elsif ($value =~ /\{\{/) {
            $self->expand($value, $depth + 1);
        } else {
            $value;
        }
    }gex;
    return $template;
}

package main;
my $engine = Fixture::Expander->new(
    values => {
        profile => { name => "Équipe 北", code => 'demo' },
        heading => '{{profile.name}} report',
    }
)->register_filter('upper', sub { uc $_[0] });

my $template = <<'TEMPLATE';
# {{heading}}
Code: {{profile.code | upper}}
Missing: {{profile.unknown}}
TEMPLATE

print $engine->expand($template);
