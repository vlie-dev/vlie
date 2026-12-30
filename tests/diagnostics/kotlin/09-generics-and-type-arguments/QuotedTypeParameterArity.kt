class Quoted<`T`> {
    val value: `T`<String>? = null
//                ^^^^^^^^ K09003
}
