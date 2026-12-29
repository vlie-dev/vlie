interface I
class ByObject(i: I) : I by object : I by i { fun inner() {} } { fun member() {} }
class ByWhen(x: Int) : I by when (x) { else -> make { object : I {} } } { fun member() {} }
class ByName(i: I) : I by i { fun member() {} }
