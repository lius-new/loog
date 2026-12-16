//! One short sample per built-in language, ASCII only, for the palette probe.
//! The names are the descriptions' names in `domain::language::fallback`.

pub(super) const SAMPLES: &[(&str, &str)] = &[
    ("rust", r####"/// A rectangle with integer sides.
#[derive(Debug, Clone)]
pub struct Rect<'a> {
    name: &'a str,
    w: u32,
}

impl<'a> Rect<'a> {
    pub fn area(&self) -> u32 {
        // multiply the sides
        self.w * 2 + 0x1F
    }
}

fn main() {
    let r = Rect { name: "box\n", w: 3 };
    println!("{} {}", r.name, r.area());
    let v: Vec<i64> = vec![1, 2, 3];
    if let Some(x) = v.iter().max() { return; }
}
"####),
    ("python", r####"from dataclasses import dataclass
import os, sys

@dataclass
class Shape:
    """A shape with a name.

    Used by the drawing code.
    """
    name: str = "box"

    def area(self, w: int, h: float = 2.5) -> float:
        # multiply the sides
        return w * h if w > 0 else None

def main(argv):
    shape = Shape(name=f"unit {argv[0]!r}")
    print(f"{shape.name:>8} {shape.area(3)}", 0x1F, True)
    items = {"a": 1, 'b': [x ** 2 for x in range(10)]}
"####),
    ("javascript", r####"import { readFile } from "node:fs/promises";

/** Reads a config and returns its keys. */
export async function load(path, opts = {}) {
  const text = await readFile(path, "utf8"); // read it
  const data = JSON.parse(text);
  const re = /^v(\d+)\.(\d+)$/i;
  return { keys: Object.keys(data), ok: re.test("v1.2"), n: 0xFF };
}

class Cache extends Map {
  constructor(size) { super(); this.size_ = size ?? 16; }
  get(key) { return super.get(`k:${key}`) || null; }
}
const msg = `total ${1 + 2} items\n`;
"####),
    ("typescript", r####"import type { User } from "./types";

interface Options<T> {
  readonly retries: number;
  parse?: (raw: string) => T;
}

export enum Level { Debug, Info = 2 }

export async function fetchUser(id: number, opts: Options<User>): Promise<User | undefined> {
  // try a few times
  for (let i = 0; i < opts.retries; i++) {
    const res = await fetch(`/api/users/${id}`);
    if (res.ok) return (await res.json()) as User;
  }
  return undefined;
}
@Injectable() class Service { private cache = new Map<string, number>(); }
"####),
    ("java", r####"package com.example.shop;

import java.util.List;

/**
 * A cart of items.
 * @param <T> the item type
 */
public class Cart<T extends Item> implements Iterable<T> {
    private final List<T> items = new ArrayList<>();
    private static final int MAX = 100;

    @Override
    public boolean add(T item) {
        if (items.size() >= MAX) { throw new IllegalStateException("full\n"); }
        return items.add(item); // append
    }
}
"####),
    ("c", r####"#include <stdio.h>
#include "util.h"
#define MAX(a, b) ((a) > (b) ? (a) : (b))

/* A node of a list. */
typedef struct node {
    int value;
    struct node *next;
} node_t;

static int sum(const node_t *n)
{
    int total = 0; // running total
    while (n != NULL) { total += n->value; n = n->next; }
    return total;
}

int main(int argc, char **argv) {
    printf("sum=%d\n", sum(NULL));
    return 0x0;
}
"####),
    ("cpp", r####"#include <vector>
#include <string>

namespace shop {

template <typename T>
class Cart : public Base {
public:
    explicit Cart(std::size_t cap) : cap_(cap) {}
    void add(const T& item) override {
        if (items_.size() >= cap_) throw std::runtime_error("full");
        items_.push_back(item); // append
    }
private:
    std::vector<T> items_;
    std::size_t cap_ = 0;
};

} // namespace shop
auto p = std::make_unique<shop::Cart<int>>(4);
"####),
    ("csharp", r####"using System;
using System.Collections.Generic;

namespace Shop
{
    /// <summary>A cart of items.</summary>
    public class Cart<T> where T : IItem
    {
        private readonly List<T> _items = new();
        public int Count => _items.Count;

        [Obsolete("use AddAsync")]
        public void Add(T item)
        {
            if (item is null) throw new ArgumentNullException(nameof(item));
            _items.Add(item); // append
            Console.WriteLine($"added {item.Name}, total {Count}");
        }
    }
}
"####),
    ("kotlin", r####"package com.example.shop

import kotlin.math.max

/** A cart of items. */
data class Item(val name: String, val price: Double = 0.0)

class Cart(private val limit: Int) {
    private val items = mutableListOf<Item>()

    fun add(item: Item): Boolean {
        if (items.size >= limit) return false // full
        items += item
        println("added ${item.name} for $${item.price}")
        return true
    }
}
fun main() = Cart(3).add(Item("pen", 1.5)).let { println(it) }
"####),
    ("swift", r####"import Foundation

/// A cart of items.
struct Cart<T: Item> {
    private var items: [T] = []
    let limit: Int

    mutating func add(_ item: T) throws {
        guard items.count < limit else { throw CartError.full }
        items.append(item) // append
    }
}

@MainActor
final class Store: ObservableObject {
    @Published var total = 0
    func report() { print("total: \(total)") }
}
"####),
    ("php", r####"<?php
declare(strict_types=1);

namespace App\Shop;

use App\Model\Item;

/** A cart of items. */
final class Cart
{
    private array $items = [];

    public function add(Item $item): void
    {
        // append
        $this->items[] = $item;
        echo "added {$item->name} total " . count($this->items) . "\n";
    }
}
$cart = new Cart();
$cart->add(new Item('pen', 1.5));
"####),
    ("ruby", r####"require "json"

# A cart of items.
class Cart
  include Enumerable
  attr_reader :items

  def initialize(limit = 3)
    @items = []
    @limit = limit
  end

  def add(item)
    raise ArgumentError, "full" if @items.size >= @limit
    @items << item # append
    puts "added #{item[:name]} as :ok"
    self
  end
end
cart = Cart.new.add({ name: "pen", price: 1.5 })
"####),
    ("shell", r####"#!/usr/bin/env bash
set -euo pipefail

# Build and package the app.
APP="loog"
VERSION=${1:-0.1.0}

build() {
  local target="$1"
  echo "building $APP $VERSION for ${target}"
  cargo build --release --target "$target" || return 1
}

for t in x86_64-pc-windows-msvc aarch64-apple-darwin; do
  if [[ -n "$t" ]]; then build "$t"; fi
done
ls -la dist | grep -v '^total' | wc -l
"####),
    ("powershell", r####"# Build and package the app.
param([string]$Version = "0.1.0", [switch]$Clean)

function Build-App {
    param($Target)
    Write-Host "building $Target $Version"
    Get-ChildItem -Path .\dist -Filter *.zip | Remove-Item -Force
    if ($Clean -and (Test-Path .\target)) { Remove-Item .\target -Recurse }
}

foreach ($t in @("x64", "arm64")) {
    Build-App -Target $t
}
$env:PATH += ";C:\tools"
"####),
    ("sql", r####"-- Orders per customer in the last 30 days.
CREATE TABLE orders (
    id          BIGSERIAL PRIMARY KEY,
    customer_id INTEGER NOT NULL REFERENCES customers (id),
    total       NUMERIC(10, 2) DEFAULT 0,
    created_at  TIMESTAMP DEFAULT now()
);

SELECT c.name, COUNT(*) AS orders, SUM(o.total) AS spent
FROM orders o
JOIN customers c ON c.id = o.customer_id
WHERE o.created_at > now() - INTERVAL '30 days' AND c.active = TRUE
GROUP BY c.name
HAVING SUM(o.total) > 100
ORDER BY spent DESC
LIMIT 10;
"####),
    ("lua", r####"-- A small class.
local Cart = {}
Cart.__index = Cart

--[[ Creates a cart.
     Takes a limit. ]]
function Cart.new(limit)
  return setmetatable({ items = {}, limit = limit or 3 }, Cart)
end

function Cart:add(item)
  if #self.items >= self.limit then error("full\n") end
  table.insert(self.items, item)
  print(string.format("added %s", item.name), 0xFF, nil)
end
local text = [[long
string]]
"####),
    ("dart", r####"import 'dart:async';

/// A cart of items.
class Cart<T extends Item> {
  final List<T> _items = [];
  final int limit;

  Cart({required this.limit});

  Future<bool> add(T item) async {
    if (_items.length >= limit) return false; // full
    _items.add(item);
    print('added ${item.name} for \$${item.price}');
    return true;
  }
}
@override
void main() => Cart<Item>(limit: 3);
"####),
    ("scala", r####"package com.example.shop

import scala.collection.mutable

/** A cart of items. */
case class Item(name: String, price: Double = 0.0)

class Cart(limit: Int) {
  private val items = mutable.ListBuffer.empty[Item]

  def add(item: Item): Boolean = {
    if (items.size >= limit) false // full
    else { items += item; println(s"added ${item.name}"); true }
  }
}
object Main extends App { new Cart(3).add(Item("pen", 1.5)) }
"####),
    ("objc", r####"#import <Foundation/Foundation.h>

/** A cart of items. */
@interface Cart : NSObject
@property (nonatomic, strong) NSMutableArray *items;
- (BOOL)add:(id)item;
@end

@implementation Cart
- (BOOL)add:(id)item {
    if (self.items.count >= 3) { return NO; } // full
    [self.items addObject:item];
    NSLog(@"added %@", item);
    return YES;
}
@end
"####),
    ("go", r####"package shop

import (
	"errors"
	"fmt"
)

// Cart holds items up to a limit.
type Cart struct {
	items []Item
	limit int
}

func (c *Cart) Add(item Item) error {
	if len(c.items) >= c.limit {
		return errors.New("full") // no room
	}
	c.items = append(c.items, item)
	fmt.Printf("added %s\n", item.Name)
	return nil
}
const raw = `multi
line`
"####),
    ("css", r####"@import url("base.css");
:root { --accent: #3b82f6; --gap: 1.5rem; }

/* The page header. */
header.site > nav a:hover,
.card[data-kind="wide"]::before {
  color: var(--accent);
  margin: 0 auto calc(var(--gap) * 2);
  font: 600 14px/1.4 "Inter", sans-serif;
  background: url(img/bg.png) no-repeat;
  transition: opacity .2s ease-in-out !important;
}

@media (min-width: 768px) and (prefers-color-scheme: dark) {
  #main { display: grid; grid-template-columns: repeat(3, 1fr); }
}
"####),
    ("scss", r####"@use "sass:math";
$accent: #3b82f6;
$gap: 1.5rem;

// Mixins.
@mixin card($pad: 1rem) {
  padding: $pad;
  border-radius: math.div($gap, 4);
}

.card {
  @include card(2rem);
  color: darken($accent, 10%);
  &:hover { background: rgba($accent, .1); }
  .title { font-size: #{$gap * 1.2}; }
}
"####),
    ("less", r####"@accent: #3b82f6;
@gap: 1.5rem;

// A mixin.
.card(@pad: 1rem) {
  padding: @pad;
  border-radius: (@gap / 4);
}

.panel {
  .card(2rem);
  color: darken(@accent, 10%);
  &:hover { background: fade(@accent, 10%); }
}
"####),
    ("html", r####"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Loog &amp; friends</title>
  <style>
    body { margin: 0; color: #222; }
  </style>
</head>
<body class="home dark" data-count="3">
  <!-- main navigation -->
  <nav id="top"><a href="/docs?x=1&y=2">Docs</a></nav>
  <script>
    const n = 3; // count
    document.title = `n=${n}`;
  </script>
</body>
</html>
"####),
    ("xml", r####"<?xml version="1.0" encoding="UTF-8"?>
<!-- Project file -->
<project xmlns="http://maven.apache.org/POM/4.0.0" name="loog">
  <dependencies>
    <dependency scope="test" optional="true">
      <groupId>junit</groupId>
      <version>4.13</version>
    </dependency>
  </dependencies>
  <description><![CDATA[a < b && c > d]]></description>
  <empty attr='x' />
</project>
"####),
    ("vue", r####"<template>
  <ul class="list">
    <li v-for="item in items" :key="item.id" @click="select(item)">
      {{ item.name.toUpperCase() }}
    </li>
  </ul>
</template>

<script setup>
import { ref } from "vue";
const items = ref([{ id: 1, name: "pen" }]);
function select(item) { console.log(item.id); }
</script>

<style scoped>
.list { margin: 0; color: #222; }
</style>
"####),
    ("svelte", r####"<script>
  import { onMount } from "svelte";
  export let name = "world";
  let count = 0;
  onMount(() => console.log("ready"));
</script>

{#if count > 3}
  <p class="big">Many clicks, {name}!</p>
{:else}
  <button on:click={() => count += 1}>Clicked {count}</button>
{/if}

<style>
  .big { font-size: 2rem; }
</style>
"####),
    ("json", r####"{
  "name": "loog",
  "version": "0.1.11",
  "private": true,
  "scripts": { "build": "cargo build", "test": "cargo test \"--lib\"" },
  "files": ["src", "docs"],
  "limits": { "retries": 3, "ratio": 0.75, "big": 1.5e10 },
  "enabled": true,
  "parent": null
}
"####),
    ("json5", r####"{
  // A config.
  name: 'loog',
  version: '0.1.11',
  retries: 3,
  ratio: .5,
  tags: ['a', 'b',],
  enabled: true,
  max: Infinity,
}
"####),
    ("yaml", r####"# CI workflow.
name: build
on:
  push:
    branches: [main]
env:
  RUST_LOG: "info"
  RETRIES: 3
jobs:
  test:
    runs-on: ${{ matrix.os }}
    steps:
      - uses: actions/checkout@v4
      - name: Build
        run: |
          cargo build --release
          cargo test
        timeout-minutes: 10
anchors: &base
  enabled: true
copy: *base
"####),
    ("toml", r####"# Package manifest.
[package]
name = "loog"
version = "0.1.11"
edition = "2024"
authors = ["Ada <ada@example.com>"]

[dependencies]
serde = { version = "1", features = ["derive"] }
regex = "1"

[[bin]]
name = "Loog"
path = "src/main.rs"

[profile.release]
lto = true
opt-level = 3
ratio = 0.75
"####),
    ("ini", r####"; Editor settings.
[core]
editor = vim
autocrlf = false

[user]
name = Ada
email = ada@example.com

[ui "colors"]
branch = green
retries = 3
"####),
    ("gitconfig", r####"# Git settings.
[user]
	name = Ada Lovelace
	email = ada@example.com
[core]
	autocrlf = input
	editor = "code --wait"
[remote "origin"]
	url = git@github.com:lius-new/loog.git
	fetch = +refs/heads/*:refs/remotes/origin/*
[pull]
	rebase = true
"####),
    ("markdown", r####"# Loog

A fast **editor** for _everything_, see [the docs](https://example.com/docs).

## Install

1. Download the build.
2. Run `loog --help` and read the output.

- [x] syntax colours
- [ ] plugins

> Note: this is a quote with a `code` span.

```rust
fn main() {
    println!("hello"); // greet
}
```

| name | value |
|------|-------|
| a    | 1     |
"####),
    ("rst", r####"Loog Manual
===========

A fast *editor* with **bold** claims and ``literal`` text.

.. note::
   Read the `docs <https://example.com>`_ first.

.. code-block:: python

   print("hi")

:param name: the file name
:returns: nothing

- first item
- second item
"####),
    ("diff", r####"diff --git a/src/main.rs b/src/main.rs
index 83db48f..bf2a3c1 100644
--- a/src/main.rs
+++ b/src/main.rs
@@ -1,6 +1,7 @@ fn main() {
 fn main() {
-    println!("hello");
+    let name = "loog";
+    println!("hello {name}");
 }
"####),
    ("dockerfile", r####"# Build image.
FROM rust:1.80-slim AS build
ARG VERSION=0.1.0
ENV APP_HOME=/app \
    RUST_LOG=info
WORKDIR $APP_HOME
COPY --from=base /src ./src
RUN cargo build --release && echo "built ${VERSION}"
EXPOSE 8080
CMD ["./target/release/loog", "--port", "8080"]
"####),
    ("makefile", r####"# Build the app.
CC ?= gcc
CFLAGS := -O2 -Wall
OBJS = main.o util.o

.PHONY: all clean

all: app

app: $(OBJS)
	$(CC) $(CFLAGS) -o $@ $^

%.o: %.c
	@echo "compiling $<"
	$(CC) -c $< -o $@

clean:
	rm -f app $(OBJS)
ifeq ($(OS),Windows_NT)
  EXT := .exe
endif
"####),
    ("cmake", r####"cmake_minimum_required(VERSION 3.20)
project(loog LANGUAGES CXX)

# Options.
option(WITH_TESTS "Build tests" ON)
set(CMAKE_CXX_STANDARD 20)

add_executable(loog src/main.cpp src/util.cpp)
target_link_libraries(loog PRIVATE fmt::fmt)

if(WITH_TESTS AND NOT WIN32)
  message(STATUS "tests in ${CMAKE_SOURCE_DIR}/tests")
  add_subdirectory(tests)
endif()
"####),
    ("nginx", r####"# Reverse proxy.
worker_processes auto;

events { worker_connections 1024; }

http {
    include mime.types;
    upstream app { server 127.0.0.1:8080 weight=2; }

    server {
        listen 443 ssl;
        server_name example.com;
        location ~* \.(png|jpg)$ { expires 30d; }
        location / {
            proxy_pass http://app;
            proxy_set_header Host $host;
            return 301 "https://$host$request_uri";
        }
    }
}
"####),
    ("hcl", r####"# Web server.
variable "region" {
  type    = string
  default = "eu-west-1"
}

resource "aws_instance" "web" {
  ami           = "ami-0abcdef"
  instance_type = "t3.micro"
  count         = 2
  tags = {
    Name = "web-${count.index}"
    Env  = "prod"
  }
}
output "ip" { value = aws_instance.web[0].public_ip }
"####),
    ("graphql", r####"# Users query.
query GetUser($id: ID!, $first: Int = 10) {
  user(id: $id) @include(if: true) {
    id
    name
    friends(first: $first) { edges { node { name } } }
  }
}

"""A person."""
type User implements Node {
  id: ID!
  name: String
  age: Int
}
"####),
    ("protobuf", r####"syntax = "proto3";

package shop.v1;

import "google/protobuf/timestamp.proto";

// A cart of items.
message Cart {
  int64 id = 1;
  repeated Item items = 2;
  map<string, int32> counts = 3;
  bool open = 4 [default = true];
}

service CartService {
  rpc Add (Item) returns (Cart);
}
"####),
    ("gitignore", r####"# Build output.
/target/
*.log
!keep.log
node_modules/
**/dist
build-?.tmp
[Tt]humbs.db
\#notes
"####),
    ("gitattributes", r####"# Line endings.
* text=auto
*.rs text eol=lf
*.png binary
*.lock -diff linguist-generated=true
docs/** linguist-documentation
"####),
    ("gitcommit", r####"feat(editor)!: pin the lines that open the enclosing blocks

Pin the headers of the enclosing blocks while scrolling, so the
reader keeps the context. Closes #123 and refs #7.

Release Notes:
- Added sticky scroll to the editor.

Co-Authored-By: Ada Lovelace <ada@example.com>
# Please enter the commit message for your changes.
# On branch main
"####),
    ("latex", r####"\documentclass[11pt]{article}
\usepackage{amsmath}
% A short paper.
\newcommand{\R}{\mathbb{R}}

\begin{document}
\section{Introduction}
We study $f(x) = x^2 + 1$ on \R. See Figure~\ref{fig:one} and \cite{knuth}.
\begin{equation}
  \int_0^1 x\,dx = \frac{1}{2}
\end{equation}
\textbf{Done.} 50\% of cases.
\end{document}
"####),
    ("typst", r####"#set page(margin: 2cm)
#import "template.typ": conf

= Introduction
Typst is *fast* and _simple_. See @fig:one.

#let square(n) = n * n
#show heading: it => text(blue, it)

== Results
// A comment.
The square of 4 is #square(4), and $ x^2 + 1 $ holds.
#if true [yes] else [no]
"####),
    ("elixir", r####"defmodule Shop.Cart do
  @moduledoc """
  A cart of items.
  """
  use GenServer
  alias Shop.Item

  @limit 3

  def add(cart, %Item{} = item) when is_map(item) do
    # append
    case length(cart.items) do
      n when n >= @limit -> {:error, :full}
      _ -> {:ok, %{cart | items: [item | cart.items]}}
    end
  end

  defp log(msg), do: IO.puts("added #{msg}")
end
"####),
    ("erlang", r####"-module(shop_cart).
-export([add/2]).
-record(cart, {items = [], limit = 3}).

%% Adds an item to the cart.
-spec add(term(), #cart{}) -> {ok, #cart{}} | {error, full}.
add(Item, Cart = #cart{items = Items, limit = Limit}) ->
    case length(Items) >= Limit of
        true  -> {error, full};
        false -> io:format("added ~p~n", [Item]),
                 {ok, Cart#cart{items = [Item | Items]}}
    end.
-define(MAX, 100).
"####),
    ("fish", r####"# Build and package.
set -l app loog
set version 0.1.0

function build --argument-names target
    echo "building $app $version for $target"
    cargo build --release --target $target; or return 1
end

for t in x86_64 aarch64
    if test -n "$t"
        build $t
    end
end
"####),
    ("haskell", r####"{-# LANGUAGE LambdaCase #-}
module Shop.Cart (Cart, add) where

import qualified Data.Map as M
import Data.Maybe (fromMaybe)

-- | A cart of items.
data Cart = Cart { items :: [Item], limit :: Int } deriving (Show, Eq)

add :: Item -> Cart -> Either String Cart
add item cart
  | length (items cart) >= limit cart = Left "full"
  | otherwise = Right cart { items = item : items cart }

main :: IO ()
main = putStrLn $ "total: " ++ show (0x1F + 2)
"####),
    ("julia", r####"module Shop

using Printf

# A cart of items.
struct Item
    name::String
    price::Float64
end

function total(items::Vector{Item})::Float64
    s = 0.0
    for it in items
        s += it.price # add
    end
    @printf("total: %.2f\n", s)
    return s
end

println("added $(length([1, 2, 3])) items")
end
"####),
    ("nix", r####"# A development shell.
{ pkgs ? import <nixpkgs> {} }:

let
  version = "0.1.0";
in
pkgs.mkShell {
  name = "loog-${version}";
  buildInputs = with pkgs; [ rustc cargo ];
  shellHook = ''
    echo "welcome to ${version}"
  '';
  enable = true;
}
"####),
    ("ocaml", r####"(* A cart of items. (* nested *) *)
module Cart = struct
  type item = { name : string; price : float }
  type t = { items : item list; limit : int }

  let add cart item =
    if List.length cart.items >= cart.limit then Error "full"
    else Ok { cart with items = item :: cart.items }
end

let () =
  let open Printf in
  printf "total: %d\n" (0x1F + 2)
"####),
    ("perl", r####"#!/usr/bin/perl
use strict;
use warnings;

# Count words.
my %count;
my @lines = <STDIN>;

foreach my $line (@lines) {
    chomp $line;
    next unless $line =~ /^\w+/;
    $count{$_}++ for split /\s+/, $line;
}
print "total: ", scalar(keys %count), "\n";
sub greet { my ($name) = @_; return "hello $name"; }
"####),
    ("r", r####"# Summarise a data frame.
library(dplyr)

summarise_cars <- function(df, threshold = 10L) {
  df %>%
    filter(speed > threshold, !is.na(dist)) %>%
    group_by(gear) %>%
    summarise(mean_dist = mean(dist), n = n())
}

x <- c(1.5, 2, NA, TRUE)
if (is.null(x)) stop("empty") else print(paste("n =", length(x)))
"####),
    ("zig", r####"const std = @import("std");

/// A cart of items.
const Cart = struct {
    items: std.ArrayList(Item),
    limit: usize,

    pub fn add(self: *Cart, item: Item) !void {
        if (self.items.items.len >= self.limit) return error.Full; // no room
        try self.items.append(item);
    }
};

pub fn main() !void {
    const msg = "added\n";
    std.debug.print("{s} {d}\n", .{ msg, 0x1F });
}
"####),
];

#[cfg(test)]
mod tests {
    use super::SAMPLES;
    use crate::domain::language::fallback::DESCRIPTIONS;

    #[test]
    fn every_built_in_description_has_a_sample_and_the_other_way_round() {
        for (name, _) in DESCRIPTIONS {
            assert!(
                SAMPLES.iter().any(|(sample, _)| sample == name),
                "no sample for `{name}`"
            );
        }
        for (name, _) in SAMPLES {
            assert!(
                DESCRIPTIONS.iter().any(|(description, _)| description == name),
                "a sample for `{name}`, which is not a built-in description"
            );
        }
    }
}
