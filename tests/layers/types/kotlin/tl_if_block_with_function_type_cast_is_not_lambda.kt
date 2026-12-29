fun f(a: Any) { if (a is Runnable) { a as () -> Unit
J().run1(a) } }
