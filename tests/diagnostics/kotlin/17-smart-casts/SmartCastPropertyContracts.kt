//! expect: none
class Contracts(val p: String?) {
    fun checked() {
        checkNotNull(p)
        this.p.length
        p.length
    }

    fun required() {
        requireNotNull(this.p)
        p.length
        this.p.length
    }
}
