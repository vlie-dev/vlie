//! verdict: kotlinc 2.4.20 accept h=5820faa3d2deb4ce
//! tests: K02017 lateinit-var-uninitialized
//! expect: none
class Holder {
    lateinit var name: String
}
