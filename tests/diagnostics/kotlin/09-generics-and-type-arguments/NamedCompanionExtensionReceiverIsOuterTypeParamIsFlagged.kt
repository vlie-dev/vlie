class Container<T> {
    companion object Factory {
        fun T.extFun() {}
         // ^ K09015
    }
}
