//! verdict: kotlinc 2.4.20 reject h=340b3bc86af19219 EXPOSED_SUPER_CLASS@9:17 EXPOSED_SUPER_INTERFACE@10:23 EXPOSED_PARAMETER_TYPE@11:12
private interface HiddenInterface
private open class HiddenClass
private class Container {
    class Nested
}

class Implements : HiddenInterface
class Extends : HiddenClass() //~ K04001 superclass
interface Extending : HiddenInterface //~ K04001 superinterface
fun nested(value: Container.Nested) {} //~ K04001 class-in-a-private-class

val anonymous: Any = object {
    fun take(value: HiddenClass) {}
}
