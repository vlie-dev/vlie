class Box<T : Number>(val value: T)

fun f(): Box<String>? = null
          // ^^^^^^ K09006
