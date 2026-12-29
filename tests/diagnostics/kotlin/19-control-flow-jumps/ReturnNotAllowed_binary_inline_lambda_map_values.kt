//! tests: K19009 binary-inline-lambda
//! verdict: kotlinc 2.4.20 accept h=35e154194a4b2142
//! expect: none
fun f(m: Map<String, Int?>): Map<String, Int>? {
    return m.mapValues { (_, v) ->
        if (v == null) return null
        v + 1
    }
}

class Mapper(private val values: Map<String, Int?>) {
    fun map(): Map<String, Int>? {
        val mapped = values.mapValues { (_, value) ->
            if (value == null) return null
            value + 1
        }.filter { (_, value) -> value > 0 }
        return mapped
    }
}
