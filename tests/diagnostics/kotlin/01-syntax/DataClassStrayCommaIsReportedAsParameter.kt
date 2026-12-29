data class Leading(, val y: Int)
//~^ K01028 stray-comma
//~^^ K14006 stray-comma-in-data-class

data class Doubled(val x: Int,, val y: Int)
//~^ K01028 stray-comma
//~^^ K14006 stray-comma-in-data-class

data class Trailing(val x: Int, val y: Int,)

class Plain(, val y: Int)
//~^ K01028 stray-comma
