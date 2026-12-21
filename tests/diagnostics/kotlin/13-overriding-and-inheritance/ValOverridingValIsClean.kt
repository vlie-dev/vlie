//! expect: none
abstract class Config {
    abstract val name: String
}

abstract class NamedConfig : Config() {
    abstract override val name: String
}
