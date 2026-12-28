#!/usr/bin/env python3
"""Divides the iOS tests between shards, and proves afterwards that every one ran.

scripts/ios/shards.sh calls this; nobody else needs to.

  shards.py plan ENUMERATED OUT SHARDS     the plan, from xcodebuild's own list of tests
  shards.py args PLAN SHARD                one -only-testing name a line
  shards.py report PLAN SHARD XCRESULT EXIT OUT
                                           what one shard ran, from its result bundle
  shards.py check REPORT                   fails, naming tests, if the one shard failed
  shards.py merge PLAN REPORT_DIR          adds the shards up; fails unless every test
                                           in the plan ran exactly once and none failed

The unit of a shard is a class (or a Swift Testing suite), never one test: the
tests of a class may count on running one after another on one device. The list
comes from the built bundle, so a new class is in the plan without anyone
adding it here. What the runs are compared by is names, not only numbers.

From the environment, for `plan`: ONLY, as for make ios-test. For `merge`:
TIMES, ONLY (a run of a part is not used to update the durations).
"""

import collections
import json
import os
import re
import subprocess
import sys
from urllib.parse import unquote

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
# Seconds each class took, written by `make ios-test-durations`.
KNOWN = os.path.join(ROOT, "scripts", "ios", "test-durations.tsv")
# For a class nobody has timed: seconds for each of its tests.
GUESS = {"FerryUITests": 60.0}
GUESS_OTHER = 0.5

# Classes whose sources use the test stores (make stores-up) share servers
# that are the Mac's and not the simulator's, so they stay in one shard and
# run one after another, as they always have. Found by reading the sources.
STORES = re.compile(r"\bSetupStores\.|\b(?:11445|11446|18080|18443|19000)\b")
DECLARES = re.compile(
    r"^\s*(?:@\w+\s+)*(?:(?:final|public|private|nonisolated)\s+)*(?:class|struct|actor|enum|extension)\s+(\w+)", re.M)


def die(message):
    sys.stderr.write("ferry: %s\n" % message)
    sys.exit(1)


def test_name(identifier):
    """One spelling for a test: xcodebuild's list says testX() where the
    result bundle says testX, for an XCTest."""
    return identifier[:-2] if identifier.endswith("()") else identifier


def class_of(test):
    return "/".join(test.split("/")[:2])


def read_durations(path):
    known = {}
    if os.path.exists(path):
        with open(path) as lines:
            for line in lines:
                fields = line.rstrip("\n").split("\t")
                if len(fields) == 2 and not line.startswith("#"):
                    known[fields[0]] = float(fields[1])
    return known


def local_durations_path(plan_path):
    return os.path.join(os.path.dirname(plan_path), "durations.tsv")


def classes_sharing_stores():
    found = set()
    for target in ("FerryTests", "FerryUITests"):
        for folder, _, files in os.walk(os.path.join(ROOT, "apple", target)):
            for name in files:
                if not name.endswith(".swift") or name.startswith("._"):
                    continue
                with open(os.path.join(folder, name), encoding="utf-8") as source:
                    text = source.read()
                if STORES.search(text):
                    found.update("%s/%s" % (target, c) for c in DECLARES.findall(text))
    return found


def plan(enumerated, out, wanted):
    with open(enumerated) as f:
        listed = json.load(f)
    if listed.get("errors"):
        die("xcodebuild could not list the tests: %s" % listed["errors"])
    tests = []
    for value in listed["values"]:
        for entry in value["enabledTests"]:
            # A base class with no test of its own is listed as a bare class.
            if entry["identifier"].count("/") >= 2:
                tests.append(test_name(entry["identifier"]))
    if not tests:
        only = os.environ.get("ONLY")
        die("no test to run%s." % (": nothing matches ONLY=%s" % only if only else ""))
    if len(set(tests)) != len(tests):
        die("two tests have one name, so a run could not be checked.")

    # A name that matches nothing would otherwise be left out in silence.
    asked = [a for a in os.environ.get("ONLY", "").split(",") if a]
    for name in asked:
        if not any((t + "/").startswith(test_name(name) + "/") for t in tests):
            die("nothing matches %s in ONLY." % name)

    sizes = collections.Counter(class_of(t) for t in tests)
    known = read_durations(KNOWN)
    known.update(read_durations(local_durations_path(out)))
    seconds = {}
    for name, count in sizes.items():
        guess = count * GUESS.get(name.split("/")[0], GUESS_OTHER)
        seconds[name] = known.get(name, guess)
    sharing = classes_sharing_stores()
    together = sorted(c for c in sizes if c in sharing)
    units = [[c] for c in sorted(sizes) if c not in sharing]
    if together:
        units.append(together)

    count = min(wanted, len(units))
    if count < wanted:
        print("Only %d group(s) of classes to divide: %d shard(s), not %d." % (len(units), count, wanted))
    # Longest first, each to the shard with the least to do.
    shards = [{"classes": [], "seconds": 0.0, "tests": 0} for _ in range(count)]
    for unit in sorted(units, key=lambda u: (-sum(seconds[c] for c in u), u)):
        least = min(shards, key=lambda s: (s["seconds"], s["tests"]))
        for name in unit:
            least["classes"].append(name)
            least["seconds"] += seconds[name]
            least["tests"] += sizes[name]
    # A class of nothing but instant tests can leave a shard empty only if
    # there are fewer units than shards, which was ruled out above.
    if any(not s["classes"] for s in shards):
        die("a shard was given no test.")

    # With ONLY, a class may be there for one of its tests: pass the names
    # as they were asked for.
    for shard in shards:
        names = []
        for name in shard["classes"]:
            single = [a for a in asked if a.count("/") >= 2 and class_of(a) == name]
            whole = not asked or any(a in (name, name.split("/")[0]) for a in asked)
            names.extend([name] if whole or not single else single)
        shard["only"] = names

    with open(out, "w") as f:
        json.dump({"tests": sorted(tests), "shards": shards}, f, indent=1)
    unknown = sorted(c for c in sizes if c not in known)
    print("%d tests in %d classes, in %d shard(s):" % (len(tests), len(sizes), count))
    for number, shard in enumerate(shards, 1):
        print("  shard %d: %d tests in %d classes, about %d min" % (
            number, shard["tests"], len(shard["classes"]), round(shard["seconds"] / 60)))
    if together and count > 1:
        print("  kept in one shard, because they share the test stores: %s" % ", ".join(together))
    if unknown:
        print("  %d classes not timed yet, so guessed: %s%s" % (
            len(unknown), ", ".join(unknown[:8]), " and more" if len(unknown) > 8 else ""))


def args(plan_path, number):
    with open(plan_path) as f:
        shards = json.load(f)["shards"]
    if not 1 <= number <= len(shards):
        die("there is no shard %d: the plan has %d." % (number, len(shards)))
    print("\n".join(shards[number - 1]["only"]))


def messages(node):
    """The failure messages under a test, wherever the bundle nests them."""
    found = []
    for child in node.get("children", []):
        if child.get("nodeType") == "Failure Message":
            found.append(child["name"])
        else:
            found.extend(messages(child))
    return found


def report(plan_path, number, bundle, status, out):
    tests = []
    if os.path.isdir(bundle):
        answer = subprocess.run(
            ["xcrun", "xcresulttool", "get", "test-results", "tests", "--path", bundle],
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        try:
            nodes = json.loads(answer.stdout.decode("utf-8")).get("testNodes", [])
        except ValueError:
            nodes = []

        def walk(node):
            if node.get("nodeType") == "Test Case":
                name = unquote(node["nodeIdentifierURL"]).split("://", 1)[1].split("/", 2)[2]
                tests.append({
                    "name": test_name(name), "result": node.get("result", "unknown"),
                    "seconds": node.get("durationInSeconds", 0), "messages": messages(node)})
                return
            for child in node.get("children", []):
                walk(child)

        for node in nodes:
            walk(node)
    with open(out, "w") as f:
        json.dump({"shard": number, "exit": status, "tests": tests}, f, indent=1)
    kinds = collections.Counter(t["result"] for t in tests)
    print("shard %d ran %d tests: %s" % (
        number, len(tests), ", ".join("%d %s" % (n, k.lower()) for k, n in sorted(kinds.items())) or "nothing"))


def failed(test):
    return test["result"] not in ("Passed", "Expected Failure", "Skipped")


def tell_failure(number, test):
    print("FAILED (shard %d) %s" % (number, test["name"]))
    for message in test["messages"][:12]:
        print("       " + message[:400])


def check(path):
    with open(path) as f:
        got = json.load(f)
    failures = [t for t in got["tests"] if failed(t)]
    for test in failures:
        tell_failure(got["shard"], test)
    if failures or got["exit"] or not got["tests"]:
        sys.exit(1)


def merge(plan_path, folder):
    with open(plan_path) as f:
        planned = json.load(f)
    problems = []
    ran = collections.Counter()
    counts = collections.Counter()
    failures = []
    skipped = []
    seconds = collections.Counter()
    for number, shard in enumerate(planned["shards"], 1):
        path = os.path.join(folder, "report-%d.json" % number)
        if not os.path.exists(path):
            problems.append("shard %d left no report" % number)
            continue
        with open(path) as f:
            got = json.load(f)
        if not got["tests"]:
            problems.append("shard %d ran nothing" % number)
        failed_here = 0
        for test in got["tests"]:
            ran[test["name"]] += 1
            seconds[class_of(test["name"])] += test["seconds"]
            if failed(test):
                counts["failed"] += 1
                failed_here += 1
                failures.append((number, test))
            elif test["result"] == "Skipped":
                counts["skipped"] += 1
                skipped.append((number, test))
            else:
                counts["passed"] += 1
        if got["exit"] != 0 and not failed_here:
            problems.append("shard %d: xcodebuild ended with %s though no test of it failed" % (number, got["exit"]))

    expected = set(planned["tests"])
    for name in sorted(expected - set(ran)):
        problems.append("never ran: %s" % name)
    for name in sorted(set(ran) - expected):
        problems.append("ran, but is not in the list of tests: %s" % name)
    for name in sorted(n for n, times in ran.items() if times > 1):
        problems.append("ran in %d places: %s" % (ran[name], name))

    for number, test in skipped:
        print("skipped (shard %d) %s%s" % (number, test["name"], ": " + test["messages"][0][:200] if test["messages"] else ""))
    for number, test in failures:
        tell_failure(number, test)
    for problem in problems[:60]:
        print("PROBLEM %s" % problem)
    if len(problems) > 60:
        print("PROBLEM and %d more" % (len(problems) - 60))
    print("%d passed, %d failed, %d skipped: %d run of the %d listed, in %d shard(s)" % (
        counts["passed"], counts["failed"], counts["skipped"], sum(ran.values()), len(expected), len(planned["shards"])))

    if not problems and not os.environ.get("ONLY") and not os.environ.get("TIMES"):
        with open(local_durations_path(plan_path), "w") as f:
            f.write("# Seconds each test class took, for dividing the tests between shards.\n")
            f.write("# Written by `make ios-test-durations` from a whole sharded run; not by hand.\n")
            # A class with a failure took as long as its failure did.
            for name in sorted(set(seconds) - {class_of(t["name"]) for _, t in failures}):
                f.write("%s\t%.1f\n" % (name, seconds[name]))
    if problems or failures or sum(ran.values()) != len(expected):
        sys.exit(1)


def main():
    a = sys.argv[1:]
    if len(a) == 4 and a[0] == "plan":
        plan(a[1], a[2], int(a[3]))
    elif len(a) == 3 and a[0] == "args":
        args(a[1], int(a[2]))
    elif len(a) == 6 and a[0] == "report":
        report(a[1], int(a[2]), a[3], int(a[4]), a[5])
    elif len(a) == 2 and a[0] == "check":
        check(a[1])
    elif len(a) == 3 and a[0] == "merge":
        merge(a[1], a[2])
    else:
        die(__doc__)


main()
