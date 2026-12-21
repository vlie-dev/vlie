fun f(s: String?) {
    var t: String? = s
    val ref = t::length
           // ^ K12011
}
