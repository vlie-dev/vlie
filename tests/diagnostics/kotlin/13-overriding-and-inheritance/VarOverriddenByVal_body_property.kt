//! tests: K13009 body-property
//! verdict: kotlinc 2.4.20 reject h=2aaa78b4d23160cb VAR_OVERRIDDEN_BY_VAL@8:23
abstract class Config {
    abstract var timeout: Int
}

abstract class FixedConfig : Config() {
    abstract override val timeout: Int
                       // ^^^^^^^ K13009
}
