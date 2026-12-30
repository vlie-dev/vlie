//! tests: K10006 classpath-suspend-lambda-receivers-are
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=bf1ac3a366a198ef
// Lambdas passed to classpath functions and constructors whose parameters are
// `suspend` function types and `suspend` extension function types.
fun plainSuspend(): suspend () -> Int = suspend { 42 }

fun sequenceBuilder(): Sequence<Int> = sequence {
    yield(1)
    this.yield(2)
    yieldAll(listOf(3, 4))
}

fun recursiveBuilder(): DeepRecursiveFunction<Int, Int> = DeepRecursiveFunction<Int, Int> { n ->
    if (n <= 1) 1 else n * callRecursive(n - 1)
}

fun inferredRecursiveBuilder(): DeepRecursiveFunction<Int, Int> = DeepRecursiveFunction { n ->
    if (n <= 1) 1 else n * callRecursive(n - 1)
}
