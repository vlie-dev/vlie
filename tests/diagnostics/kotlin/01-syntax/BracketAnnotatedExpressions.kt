//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f99791d654b073ae

@Target(AnnotationTarget.EXPRESSION, AnnotationTarget.FUNCTION, AnnotationTarget.LOCAL_VARIABLE)
@Retention(AnnotationRetention.SOURCE)
annotation class First

@Target(AnnotationTarget.EXPRESSION, AnnotationTarget.FUNCTION)
@Retention(AnnotationRetention.SOURCE)
annotation class Second(val text: String)

fun apply(block: (Int) -> Int): Int = block(1)

fun expressions(count: Int): Int {
    val one = @[First] 1
    val sum = @[First Second("sum")] (one + count)
    val function = @[First] fun(value: Int): Int = value
    @[First] expressions(one)
    @[First] val local = 2
    return sum + local + function(1)
}

fun trailingLambdas(): Int {
    val plain = apply @[First] { value -> value }
    val several = apply @[First Second("lambda")] { value -> value + 1 }
    return plain + several
}

fun blocks(count: Int): Int {
    when (count) {
        1 -> @[First Second("entry")] { return 1 }
        2 -> @First { return 2 }
        else -> {}
    }
    if (count > 3) @[First] { return 3 }
    while (count > 2) @[First Second("body")] { return 4 }
    return 5
}
