abstract class Config {
    abstract var timeout: Int
}

abstract class FixedConfig : Config() {
    abstract override val timeout: Int
                       // ^^^^^^^ K13009
}
