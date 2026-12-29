val (Int) twice get() = 1
//~^ K01004 property-receiver

fun after() { val x: Int = "" }
//~^ K08001
