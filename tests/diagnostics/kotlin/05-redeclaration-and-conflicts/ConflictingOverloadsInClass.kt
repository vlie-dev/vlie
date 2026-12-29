class Item

class Registry {
    fun add(a: Item): Int = 0 //~ K05003 in-class
    fun add(b: Item): Int = 1
     // ^^^ K05003 in-class
}
