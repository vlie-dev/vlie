class Holder<T> {
    companion object {
        val T.extProp: Int get() = 0
         // ^ K09015
    }
}
