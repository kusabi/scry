# The commands of this project. `just` alone lists them.
# Every recipe is made of plain commands: without `just`, run those by hand.
# The word `quiet` after a check means nothing: it is taken as older sessions have to say it.

set windows-shell := ["cmd.exe", "/c"]

ui := "npm --prefix apps/desktop run -s"
rust := "--workspace --all-targets --features scry-protocol/client,scry-protocol/types"
say := "node tools/quiet.ts"

_list:
    @just --list --unsorted

# Fetches what the UI needs. Once, and after package.json changed
setup:
    npm --prefix apps/desktop ci
    rustup target add i686-pc-windows-msvc

# Runs the app, and brings each change to the screen
dev:
    {{ui}} dev

# Rebuilds the engine and ends the one that runs. The app starts the new one
engine:
    cargo build -q --workspace --bin scry-engine
    node tools/inspector.ts
    cargo run -q -p scry-protocol --features client --example stop

# Starts the testbed: a program to attach to. Enter changes its values
testbed:
    cargo run -q -p scry-testbed

# Writes the types for TypeScript after a change to crates/protocol
types:
    cargo run -q -p scry-protocol --features types --example types

# Unit tests: those that something changed for. `just test name` runs only tests with that in their name
test *name:
    @node tools/tests.ts {{name}}

# Tests of the engine and debugger on the testbed. Also takes a name
test-live *name:
    @node tools/tests.ts --live {{name}}

# The live tests many times over. Only before a release that changed the debugger
soak times="50":
    @node tools/tests.ts --live --rounds {{times}}

# The page is built in: port 1420 may hold that of another checkout.
# Uses the real app like a user, where nobody sees it
test-app quiet="":
    @{{say}} "cargo build -q --workspace" "node tools/inspector.ts" "{{ui}} build" "cargo build -q -p scry-app --features tauri/custom-protocol" "{{ui}} test"

# Formats everything and fixes what a tool can fix
fix:
    cargo fmt --all
    {{ui}} fix

# Everything that must pass before a commit. Changes nothing
check quiet="":
    @{{say}} "cargo fmt --all --check" "{{ui}} check" "node tools/rules.ts" "cargo clippy -q {{rust}} -- -D warnings" "cargo clippy -q -p scry-inspector --target i686-pc-windows-msvc -- -D warnings" "cargo run -q -p scry-protocol --features types --example types check"
    @node tools/tests.ts

# Builds the release app and runs it, to use Scry rather than change it. Can be open beside `just dev`
app: build
    start "" target\release\scry-app.exe

# Makes the programs to hand out, in target/release
build:
    {{ui}} build
    cargo build --release -p scry-engine
    node tools/inspector.ts --release
    cargo build --release -p scry-app --features tauri/custom-protocol
