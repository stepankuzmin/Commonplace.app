#!/bin/sh
# Copies the compiled files of the main checkout into a new worktree, so that the first build there is shorter.
set -e
main=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
if [ "$main" = "$(git rev-parse --show-toplevel)" ]; then
	echo "This is the main checkout. Run make warm in a new worktree."
	exit
fi
mkdir -p target/llvm-cov-target
# The normal build files, and those that make check uses.
for dir in target/debug target/llvm-cov-target/debug; do
	if [ -e "$dir" ]; then
		echo "$dir is already here."
		continue
	elif [ ! -d "$main/$dir" ]; then
		echo "The main checkout has no $dir."
		continue
	fi
	# A clone takes no space until a file changes. Where macOS cannot clone, cp -c silently makes a full copy of many gigabytes.
	if [ "$(stat -f %d "$main/$dir")" != "$(stat -f %d target)" ] || ! df -T apfs target >/dev/null 2>&1; then
		echo "Copied nothing: macOS can clone files only inside one APFS volume, and $main/$dir and this worktree are not on one." >&2
		exit 1
	fi
	echo "Cloning $dir from the main checkout. This waits while a build runs there."
	rm -rf "$dir.partial"
	# Cargo takes the same lock, so no build changes the files during the copy. cp -p keeps the times that cargo compares.
	lockf -k -n "$main/$dir/.cargo-build-lock" cp -cRp "$main/$dir" "$dir.partial"
	mv "$dir.partial" "$dir"
done
