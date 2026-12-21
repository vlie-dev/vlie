enum class Status { OK, FAIL }

class Holder {
    lateinit var s: Status.OK
                        // ^^ K06003
}
