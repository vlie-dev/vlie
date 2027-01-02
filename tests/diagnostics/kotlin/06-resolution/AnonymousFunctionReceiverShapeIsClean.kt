//! verdict: kotlinc 2.5.0 accept h=a91f7bd8cb674499
//! tests: K06008 anonymous-function-receiver-overload
//! tests: K11003 anonymous-function-receiver-overload
//! expect: none
fun plain(callback: () -> Int): String = "none"
fun plain(callback: (Int) -> Int): Int = 0
fun extend(callback: Int.() -> Int): Int = 1
fun extend(callback: Int.(Int) -> Int): String = "pair"
val receiver: Int = plain(fun Int.(): Int { return this })
val receiverAndValue: String = extend(fun Int.(value: Int): Int { return value })
val lambda: String = extend { value -> value }
fun interface ExtensionAction { fun Int.apply(): Int }
fun useSam(callback: ExtensionAction): Int = 2
val samValue: Int = useSam(fun(value: Int): Int { return value })
val samReceiver: Int = useSam(fun Int.(): Int { return this })
