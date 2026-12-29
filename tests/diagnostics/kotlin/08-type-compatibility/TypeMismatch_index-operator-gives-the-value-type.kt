//! verdict: kotlinc 2.4.20 reject h=52de2728295f377e INITIALIZER_TYPE_MISMATCH@3:16
fun element(names: Map<String, String>, key: String) {
    val n: Int = names[key]!!
              // ^^^^^^^^^^^ K08001 index-operator-gives-the-value-type
}
