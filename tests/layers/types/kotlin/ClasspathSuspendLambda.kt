// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun plainSuspend(): suspend () -> Int = suspend { 42 }

fun sequenceBuilder(): Sequence<Int> = sequence {
    yield(1)
}

fun recursiveBuilder(): DeepRecursiveFunction<Int, Int> = DeepRecursiveFunction<Int, Int> { n ->
    if (n <= 1) 1 else n * callRecursive(n - 1)
}
