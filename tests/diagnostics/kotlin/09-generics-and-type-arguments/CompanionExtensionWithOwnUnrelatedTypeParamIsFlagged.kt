class Box<T> {
    companion object {
        fun <U> T.extFun(u: U) {}
             // ^ K09015
    }
}
