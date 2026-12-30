class Input
class First
class Second
typealias FirstHandler = (Input) -> First
typealias SecondHandler = (Input) -> Second
@JvmName("firstExtension")
fun FirstHandler.convert(): Int = 1
@JvmName("secondExtension")
fun SecondHandler.convert(): String = ""
fun first() = { _: Input -> First() }.convert()
fun second(handler: SecondHandler) = handler.convert()
fun <T : FirstHandler> bounded(handler: T) = handler.convert()
fun local(handler: FirstHandler): Int {
    fun FirstHandler.pick(): Int = 1
    fun SecondHandler.pick(): String = ""
    return handler.pick()
}
