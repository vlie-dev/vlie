//! tests: J14023 sealed-direct-supertype
//! expect: none
//! verdict: javac 27.0.1.1 accept h=430167eb51c97b66
sealed interface Shape permits Square, Round {}

non-sealed class Square implements Shape {}

non-sealed interface Round extends Shape {}
