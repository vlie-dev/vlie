fun <T> f() where T : Comparable<T>, T : String.() -> Unit = Unit
  // ^ K09012
