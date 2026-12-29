fun f(): String {
    val o = object {
        val z: String
        init {
            z = "OK"
        }
    }
    return o.z
}
