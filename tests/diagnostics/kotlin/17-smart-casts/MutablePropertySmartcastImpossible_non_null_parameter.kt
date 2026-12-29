// A use that needs the narrowed type still reports the impossible smart cast.
class Task {
    var s: String? = null
    fun take(x: String) {}
    fun pass() { if (s != null) take(s) }
                                  // ^ K17001 non-null-parameter
    fun member(): Int { if (s != null) return s.length; return 0 }
                                           // ^ K17001 member-call-receiver
}
