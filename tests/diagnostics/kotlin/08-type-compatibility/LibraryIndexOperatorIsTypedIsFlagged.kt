fun element(names: Map<String, String>, key: String) {
    val n: Int = names[key]!!
              // ^^^^^^^^^^^ K08001 index-operator-gives-the-value-type
}
