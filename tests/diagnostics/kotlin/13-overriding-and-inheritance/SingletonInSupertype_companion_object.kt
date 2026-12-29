//! tests: K13014 companion-object
class Host {
    companion object
}

class Derived : Host.Companion //~ K13014 companion-object
