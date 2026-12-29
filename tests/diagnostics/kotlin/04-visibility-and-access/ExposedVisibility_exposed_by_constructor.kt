//! tests: K04001 exposed-by-constructor
//! verdict: kotlinc 2.4.20 reject h=89c5ebcbe96a1e8a EXPOSED_PARAMETER_TYPE@6:25 EXPOSED_PARAMETER_TYPE@7:23 EXPOSED_PROPERTY_TYPE_IN_CONSTRUCTOR_ERROR@9:58 EXPOSED_PROPERTY_TYPE_IN_CONSTRUCTOR_ERROR@12:21 EXPOSED_PARAMETER_TYPE@15:17
private class Hidden
internal class Module

class PublicConstructor(hidden: Hidden) //~ K04001 public-constructor
class PrivateProperty(private val hidden: Hidden) //~ K04001 the-parameter-is-public
class PrivateConstructor private constructor(hidden: Hidden)
class PrivateConstructorProperty private constructor(val hidden: Hidden) //~ K04001 the-property-is-public
class PrivateEverything private constructor(private val hidden: Hidden)
sealed class Sealed(hidden: Hidden, module: Module)
enum class Mode(val module: Module?) { ON(null) } //~ K04001 enum-property

class Secondary {
    constructor(hidden: Hidden) //~ K04001 secondary-constructor
    private constructor(hidden: Hidden, count: Int)
}
class PrivatePlainParameter private constructor(hidden: Hidden)
