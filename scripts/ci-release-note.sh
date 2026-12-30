#!/bin/sh
# Prints, for the packaging workflow, what the draft of a release says at
# its top about the run that filled it: which packages are not in it, and
# that the tests did not pass or did not run. Prints nothing when every
# package was built and the tests passed.
#
# A draft is given whatever packages were built. A platform that failed to
# build leaves its package out, and so does one whose machines never came:
# on 2026-12-30 GitHub had no macOS runner for an hour, the tests and the
# macOS package did not run, and the Windows package that was built went
# nowhere. Nothing is held back for that any more; the draft says what it
# lacks instead, where it is read before it is published.
#
# Reads TEST, MACOS, WINDOWS and LINUX: the results of those jobs as GitHub
# Actions tells them (success, failure, cancelled, skipped).
#
# What is printed stands between two marks, so that the workflow can take
# it out of a draft again when a later run says otherwise.
set -eu

# How a job that did not succeed ended, in words.
ended() {
    case "$1" in
        failure) echo "失败了" ;;
        *) echo "没有运行" ;;
    esac
}

lines=""
add() {
    lines="$lines> - $1
"
}

for platform in MACOS:macOS WINDOWS:Windows LINUX:Linux; do
    variable=${platform%%:*}
    name=${platform#*:}
    result=$(eval "printf '%s' \"\${$variable:-}\"")
    if [ "$result" != "success" ]; then
        add "没有 $name 的包：这一步$(ended "$result")"
    fi
done
case "${TEST:-}" in
    success) ;;
    failure) add "测试没有通过" ;;
    *) add "测试没有运行" ;;
esac

if [ -n "$lines" ]; then
    echo "<!-- fastText:incomplete -->"
    echo "> **这个草稿还不完整，发布前先看一眼：**"
    printf '%s' "$lines"
    echo ">"
    echo "> 在这次运行的页面上点 Re-run failed jobs 可以只补缺的部分。"
    echo "<!-- /fastText:incomplete -->"
fi
