//! expect: none
abstract class Config {
    abstract var timeout: Int
}

abstract class MutableConfig : Config() {
    abstract override var timeout: Int
}
