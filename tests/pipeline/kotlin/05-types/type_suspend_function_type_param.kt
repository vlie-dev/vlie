val foo: String.(suspend () -> Unit) -> Unit = {}
val bar: ((suspend (Int) -> String)) -> Unit = {}
