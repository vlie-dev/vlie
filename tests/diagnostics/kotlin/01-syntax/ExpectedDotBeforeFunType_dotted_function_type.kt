//! expect: none
//! tests: K01060 dotted-function-type
//! verdict: kotlinc 2.4.20 accept h=b72c92088ef15fb1
val f: Int.() -> Unit = {}
