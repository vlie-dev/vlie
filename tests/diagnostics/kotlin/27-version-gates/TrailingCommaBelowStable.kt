//! language-version: 1.3
fun add(a: Int, b: Int,) = a + b //~ K27010 trailing-comma-below-1-4
val sum = add(1, 2,) //~ K27010 trailing-comma-below-1-4
