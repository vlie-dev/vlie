//! expect: none
//! tests: K12004 contract-on-property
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
