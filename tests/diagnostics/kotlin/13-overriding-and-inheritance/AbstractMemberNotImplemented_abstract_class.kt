//! tests: K13005 abstract-class
//! expect: none
interface Service {
    fun start()
}

abstract class Middle : Service
