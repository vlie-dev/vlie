class Box<T>(val value: T) where T : Number, T : Comparable<T>

fun f(): Box<String>? = null
          // ^^^^^^ K09006
