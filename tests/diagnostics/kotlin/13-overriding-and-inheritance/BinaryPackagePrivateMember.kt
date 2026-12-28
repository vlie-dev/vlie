//! tests: K13003 binary-package-private
//! verdict: kotlinc 2.4.20 reject h=b8ce88df9f0a4536 CANNOT_OVERRIDE_INVISIBLE_MEMBER@8:5
class Watcher : Thread() {
    fun clearReferences() {}
}

class Intruder : Thread() {
    override fun clearReferences() {}
//               ^^^^^^^^^^^^^^^ K13003
}
