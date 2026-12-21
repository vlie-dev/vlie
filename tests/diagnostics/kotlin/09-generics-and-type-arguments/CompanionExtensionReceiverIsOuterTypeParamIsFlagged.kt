class Box<T> {
    companion object {
        fun T.extFun() {}
         // ^ K09015
    }
}
