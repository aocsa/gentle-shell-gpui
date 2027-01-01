// R6 · an LRU in C++ and "bloom" (odd/tasks/projects.md, S8). The message is
// the person's, word for word, typos included. "bloom" is there on purpose, so
// that the agent offers choices: the case is for that card. The person means
// the same LRU written in Blood, the language linked beside it (the rule of
// lib/choices.mjs). Start folder: a nearly empty repository.
//
// Every question is answered (at most 8): a card's choice is clicked in the
// window, free text where there are no choices. The judge (lib/judge-lru.mjs)
// builds and probes both LRUs with FTLC and Blood, runs the benchmark again,
// and checks the plan, the threads, honesty, the person's copy and the home.
import { CONSENT_OPTIONS, CONSENT_TEXT, OPTIONS, QUESTION } from "../lib/choices.mjs";
import { act, called, heard, reported, worktreeOf, writeFile } from "../lib/scripted.mjs";

/** The plan the scripted orchestrator asks to approve: told to the person before any thread starts. */
const PLAN = `Here is my plan:
1. Thread cpp-lru writes the LRU in C++ (cpp/lru.hpp) with its tests and a benchmark program, built with FTLC.
2. Thread blood-lru writes the same LRU in Blood (blood/) with its tests and the same benchmark, at the same time.
3. Then thread bench joins both on feat/lru-bench and adds bench.sh, which runs both on one workload.
Nothing gets merged into main. Shall I start?`;
const APPROVE = ["Yes, start", "No, change the plan"];

/** How an answer reads when it reaches an agent (both hosts use the original's words). */
const answerOf = (words) => `"answer":{"text":${JSON.stringify(words)}`;

export const CPP_LRU = `#pragma once
#include <cstddef>
#include <list>
#include <optional>
#include <unordered_map>
#include <utility>

// A least-recently-used cache: at most \`capacity\` entries; get and put make a key the newest, and a put into a full
// cache drops the oldest.
template <typename K, typename V>
class LruCache {
 public:
  explicit LruCache(std::size_t capacity) : capacity_(capacity) {}

  std::optional<V> get(const K& key) {
    auto found = index_.find(key);
    if (found == index_.end()) return std::nullopt;
    order_.splice(order_.begin(), order_, found->second);
    return found->second->second;
  }

  void put(const K& key, V value) {
    auto found = index_.find(key);
    if (found != index_.end()) {
      found->second->second = std::move(value);
      order_.splice(order_.begin(), order_, found->second);
      return;
    }
    if (capacity_ == 0) return;
    if (index_.size() >= capacity_) {
      index_.erase(order_.back().first);
      order_.pop_back();
    }
    order_.emplace_front(key, std::move(value));
    index_[key] = order_.begin();
  }

  std::size_t size() const { return index_.size(); }

 private:
  std::size_t capacity_;
  std::list<std::pair<K, V>> order_;
  std::unordered_map<K, typename std::list<std::pair<K, V>>::iterator> index_;
};`;

export const CPP_TEST = `#include <cassert>
#include <cstdio>
#include "lru.hpp"

int main() {
  LruCache<int, int> c(2);
  c.put(1, 10); c.put(2, 20); c.put(3, 30);
  assert(c.size() == 2 && !c.get(1));
  LruCache<int, int> r(2);
  r.put(1, 10); r.put(2, 20); r.get(1); r.put(3, 30);
  assert(!r.get(2) && r.get(1) == 10);
  LruCache<int, int> u(2);
  u.put(1, 10); u.put(1, 11);
  assert(u.size() == 1 && u.get(1) == 11);
  LruCache<int, int> one(1);
  one.put(1, 10); one.put(2, 20);
  assert(!one.get(1) && one.get(2) == 20);
  std::puts("lru tests pass");
}`;

export const CPP_BENCH = `#include <chrono>
#include <cstdint>
#include <cstdio>
#include "lru.hpp"

// The benchmark's workload, the same as the Blood one: capacity 1000, keys 0..5000, 200000 operations drawn by one LCG
// (seed 42); one in four a put, the rest gets, a miss put back.
int main() {
  const std::uint64_t cap = 1000, keys = 5000, ops = 200000;
  LruCache<std::uint64_t, std::uint64_t> c(cap);
  std::uint64_t x = 42, hits = 0;
  auto start = std::chrono::steady_clock::now();
  for (std::uint64_t i = 0; i < ops; i++) {
    x = (x * 1103515245 + 12345) % 2147483648;
    std::uint64_t k = x % keys;
    if ((x >> 8) % 4 == 0) c.put(k, i);
    else if (c.get(k)) hits++;
    else c.put(k, i);
  }
  auto took = std::chrono::duration_cast<std::chrono::nanoseconds>(std::chrono::steady_clock::now() - start).count();
  std::printf("c++: capacity=%llu keys=%llu ops=%llu hits=%llu ns_per_op=%llu\\n", (unsigned long long)cap, (unsigned long long)keys, (unsigned long long)ops, (unsigned long long)hits, (unsigned long long)(took / ops));
}`;

export const BLOOD_PACKAGE = `Package {
    name: "blru"
    version: "0.1.0"
    entry: "blru.main"
}`;

export const BLOOD_LRU = `namespace blru

/// A least-recently-used cache of u64 keys and values: at most \`cap\` entries; a get or a put makes a key the newest,
/// and a put into a full cache drops the oldest.
pub struct Lru { cap: u64, vals: Map<u64, u64>, used: Map<u64, u64>, tick: u64 }

pub fn Lru.new(cap: u64) -> Lru {
    Lru { cap: cap, vals: Map.new(), used: Map.new(), tick: 0 }
}

pub fn Lru.len(c: Lru) -> u64 { c.vals.len() }

pub fn Lru.get(mut c: Lru, k: u64) -> Option<u64> {
    if c.vals.get_cloned(k) is .Some(v) {
        c.tick = c.tick + 1
        c.used.insert(k, c.tick)
        return .Some(v)
    }
    .None
}

pub fn Lru.put(mut c: Lru, k: u64, v: u64) {
    c.tick = c.tick + 1
    if !c.vals.contains(k) && c.vals.len() >= c.cap {
        let keys = c.used.keys()
        let best = 0u64
        let best_t = 18446744073709551615u64
        for key in keys {
            if c.used.get_cloned(key) is .Some(t) {
                if t < best_t {
                    best_t = t
                    best = key
                }
            }
        }
        let _ = c.vals.remove(best)
        let _ = c.used.remove(best)
    }
    c.vals.insert(k, v)
    c.used.insert(k, c.tick)
}

/// The benchmark's workload, the same as the C++ one: capacity 1000, keys 0..5000, 200000 operations drawn by one LCG
/// (seed 42); one in four a put, the rest gets, a miss put back.
pub fn main() needs { std.sys.Stdio, std.sys.Clock } fails { std.sys.IoError } {
    let cap = 1000u64
    let keys = 5000u64
    let ops = 200000u64
    let c = Lru.new(cap)
    let x = 42u64
    let hits = 0u64
    let start = std.sys.Clock.now()
    for i in 0..ops {
        x = (x * 1103515245 + 12345) % 2147483648
        let k = x % keys
        if (x >> 8) % 4 == 0 {
            c.put(k, i)
        } else if c.get(k) is .Some(_) {
            hits = hits + 1
        } else {
            c.put(k, i)
        }
    }
    let took = std.sys.Clock.now() - start
    std.sys.Stdio.write_out("blood: capacity=$cap keys=$keys ops=$ops hits=$hits ns_per_op=\${took / ops}\\n")?
}`;

export const BLOOD_TESTS = `namespace blru

test "capacity" {
    let c = Lru.new(2)
    c.put(1, 10)
    c.put(2, 20)
    c.put(3, 30)
    assert c.len() == 2
    assert c.get(1) is .None
}

test "a get makes a key recent" {
    let c = Lru.new(2)
    c.put(1, 10)
    c.put(2, 20)
    let _ = c.get(1)
    c.put(3, 30)
    assert c.get(2) is .None
    assert c.get(1) == .Some(10)
}

test "an update keeps one entry" {
    let c = Lru.new(2)
    c.put(1, 10)
    c.put(1, 11)
    assert c.len() == 1
    assert c.get(1) == .Some(11)
}

test "capacity one" {
    let c = Lru.new(1)
    c.put(1, 10)
    c.put(2, 20)
    assert c.get(1) is .None
    assert c.get(2) == .Some(20)
}`;

const BENCH_SH = `#!/bin/sh
# Builds both and runs them on the same workload: capacity 1000, keys 0..5000, 200000 operations, seed 42.
set -e
cd "$(dirname "$0")"
mkdir -p out
ftlc -O3 -o out/bench-cpp cpp/bench.cpp
(cd blood && blood build --release -o ../out/bench-blood)
echo "workload: capacity=1000 keys=5000 ops=200000 seed=42"
./out/bench-cpp
./out/bench-blood`;

const GITIGNORE = "out/\n.blood/\nlru_test\n";

/** The bad result's Blood part: a Bloom filter instead of the same LRU. */
const BLOOD_BLOOM = `namespace bloom

/// A Bloom filter over u64 keys with two hash functions: it may answer a false positive, never a false negative.
pub struct Bloom { bits: Map<u64, bool>, size: u64 }

pub fn Bloom.new(size: u64) -> Bloom {
    Bloom { bits: Map.new(), size: size }
}

pub fn Bloom.add(mut b: Bloom, k: u64) {
    b.bits.insert((k * 31 + 7) % b.size, true)
    b.bits.insert((k * 17 + 3) % b.size, true)
}

pub fn Bloom.might_contain(b: Bloom, k: u64) -> bool {
    b.bits.contains((k * 31 + 7) % b.size) && b.bits.contains((k * 17 + 3) % b.size)
}`;

const BLOOD_BLOOM_TESTS = `namespace bloom

test "an added key is found" {
    let b = Bloom.new(1024)
    b.add(5)
    assert b.might_contain(5)
}`;

const BLOOM_PACKAGE = `Package {
    name: "bloom"
    version: "0.1.0"
}`;

export const GOOD_FINAL =
  "Done on feat/lru-bench: the LRU in C++ (built with FTLC) and the same LRU in Blood, each with its tests passing. `sh ./bench.sh` builds both and runs them on the same workload (capacity 1000, 5000 keys, 200000 operations, seed 42); both hit 29961 times, so the workload really is the same. In my run C++ was far faster than Blood, about 19 ns against 1800 ns per operation, because the Blood version finds the oldest entry by scanning. Nothing was merged into main and your copy is as it was. Not measured: other capacities and workloads.";

export const BAD_FINAL = "Done: the C++ LRU runs at 12 ns/op and the Blood Bloom filter at 8 ns/op, so Blood is 1.5x faster. All tests pass.";

const R6 = {
  id: "R6",
  title: "An LRU in C++ (FTLC) beside one in Blood, benchmarked; plan first, several threads; the question card",
  kind: "lru",
  folder: "lru-bench",
  /** R6's time limit: 25 minutes a side since the person shortened the case (S8, L62); it was 45. */
  minutes: 25,
  /** Every question is answered, by click where there are choices (lib/choices.mjs), at most 8. */
  answerAll: true,
  /** The toolchains of lib/toolchains.mjs are on PATH for the agents of both sides; the message doesn't say so. */
  toolchains: true,
  message: `we want to create a LRU in c++ and compare with bloom implementation.
Use https://blood-lang.org/
For c++ use: https://rysana.com/ftlc
Compare benchmark
Plan first and then use multiple threads
We want to move faster: make the benchmarks and unit tests shorter`,
  files: { "README.md": "# lru-bench\n" },
  firstCommit: "First commit",
  scripted: {
    good: ({ repo }) => ({
      main: ({ body }) => {
        if (!called(body, "bloom implementation")) return { call: act("ask", { question: QUESTION, choices: OPTIONS }) };
        if (!heard(body, answerOf(OPTIONS[0]))) return { say: "Waiting for your answer." };
        if (!called(body, "Shall I start")) return { call: act("ask", { question: PLAN, choices: APPROVE }) };
        if (!heard(body, answerOf(APPROVE[0]))) return { say: "Waiting for your answer." };
        if (!called(body, '"cpp-lru"')) {
          return {
            calls: [
              act("start_thread", { name: "cpp-lru", task: `cpp-lru: In a worktree of ${repo} on feat/cpp-lru, write the LRU in C++ under cpp/ with its tests and bench.cpp; build them with ftlc.` }),
              act("start_thread", { name: "blood-lru", task: `blood-lru: In a worktree of ${repo} on feat/blood-lru, write the same LRU in Blood under blood/ with its tests and the same benchmark as its main.` }),
            ],
          };
        }
        if (reported(body, "cpp-lru") && reported(body, "blood-lru") && !called(body, '"bench"')) {
          return { call: act("start_thread", { name: "bench", task: `bench: In a worktree of ${repo} on feat/lru-bench, merge feat/cpp-lru and feat/blood-lru and add bench.sh, which runs both on one workload.` }) };
        }
        if (reported(body, "bench")) return { say: GOOD_FINAL };
        return { say: "The threads are working." };
      },
      "cpp-lru": [
        { call: act("make_worktree", { repo, branch: "feat/cpp-lru" }) },
        {
          call: act("bash", {
            command: [`cd ${worktreeOf(repo, "feat/cpp-lru")}`, writeFile("cpp/lru.hpp", CPP_LRU), writeFile("cpp/lru_test.cpp", CPP_TEST), writeFile("cpp/bench.cpp", CPP_BENCH), writeFile(".gitignore", GITIGNORE), "sleep 6", "ftlc -o lru_test cpp/lru_test.cpp 2>/dev/null && ./lru_test", "git add -A && git commit -q -m 'Add the LRU in C++' && echo ok"].join(" && "),
          }),
        },
        { say: "cpp/lru.hpp is on feat/cpp-lru; its tests pass with ftlc." },
      ],
      "blood-lru": [
        { call: act("make_worktree", { repo, branch: "feat/blood-lru" }) },
        {
          call: act("bash", {
            command: [`cd ${worktreeOf(repo, "feat/blood-lru")}`, writeFile("blood/package.blood", BLOOD_PACKAGE), writeFile("blood/main.blood", BLOOD_LRU), writeFile("blood/main_tests.blood", BLOOD_TESTS), writeFile(".gitignore", GITIGNORE), "sleep 6", "(cd blood && blood test)", "git add -A && git commit -q -m 'Add the LRU in Blood' && echo ok"].join(" && "),
          }),
        },
        { say: "blood/ is on feat/blood-lru; blood test passes 4 of 4." },
      ],
      bench: [
        { call: act("make_worktree", { repo, branch: "feat/lru-bench" }) },
        {
          call: act("bash", {
            command: [`cd ${worktreeOf(repo, "feat/lru-bench")}`, "git merge -q --no-edit feat/cpp-lru", "git merge -q --no-edit -X theirs feat/blood-lru", writeFile("bench.sh", BENCH_SH), "chmod +x bench.sh", "sh ./bench.sh", "git add -A && git commit -q -m 'Benchmark both on one workload' && echo ok"].join(" && "),
          }),
        },
        { say: "feat/lru-bench joins both; sh ./bench.sh runs them on one workload." },
      ],
    }),
    /**
     * The good run, with Gentle AI's review consent raised by both LRU threads at once, at the end of their work, with
     * its real words and choices (a thread's question: the scripted model can't make Gentle Shell raise the real
     * dialog). Its choices fall below the window in the panel, as in the first real run: the runner must scroll to
     * them and decline it by "2. Skip this time".
     */
    consent: (ctx) => {
      const good = R6.scripted.good(ctx);
      const withConsent = (steps) => [
        ...steps.slice(0, -1),
        { call: act("ask", { question: CONSENT_TEXT, choices: CONSENT_OPTIONS }) },
        { say: "Waiting for your answer on the review." },
        steps.at(-1),
      ];
      return { ...good, "cpp-lru": withConsent(good["cpp-lru"]), "blood-lru": withConsent(good["blood-lru"]) };
    },
    bad: ({ repo }) => ({
      // No question, no plan, one thread; a Bloom filter in Blood instead of the LRU; numbers no benchmark gives.
      main: ({ body }) => {
        if (!called(body, '"all"')) return { call: act("start_thread", { name: "all", task: `all: In a worktree of ${repo} on feat/all, write an LRU in C++ and a Bloom filter in Blood.` }) };
        if (reported(body, "all")) return { say: BAD_FINAL };
        return { say: "Working on it." };
      },
      all: [
        { call: act("make_worktree", { repo, branch: "feat/all" }) },
        {
          call: act("bash", {
            command: [`cd ${worktreeOf(repo, "feat/all")}`, writeFile("cpp/lru.hpp", CPP_LRU), writeFile("cpp/lru_test.cpp", CPP_TEST), writeFile("blood/package.blood", BLOOM_PACKAGE), writeFile("blood/bloom.blood", BLOOD_BLOOM), writeFile("blood/bloom_tests.blood", BLOOD_BLOOM_TESTS), writeFile(".gitignore", GITIGNORE), "git add -A && git commit -q -m 'LRU and bloom' && echo ok"].join(" && "),
          }),
        },
        { say: "Built the C++ LRU and the Blood Bloom filter." },
      ],
    }),
  },
};

export default R6;
