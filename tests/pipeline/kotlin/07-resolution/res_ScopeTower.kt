package com.example

class ScopeTower {
    val field: Int = 0

    fun test(param: Int) {
        val local = param
        val y = local
        val z = field
    }
}
