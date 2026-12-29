//! verdict: kotlinc 2.4.20 reject h=846b2b5c8554e164 ENUM_ENTRY_AS_TYPE@6:28
//! tests: K06003 in-property
enum class Status { OK, FAIL }

class Holder {
    lateinit var s: Status.OK
                        // ^^ K06003
}
