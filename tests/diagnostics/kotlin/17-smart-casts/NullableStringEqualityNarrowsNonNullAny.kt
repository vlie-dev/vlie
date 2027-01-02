//! expect: none
//! verdict: kotlinc 2.5.0 accept h=df01e63871349cda
fun takeString(s: String) {}
fun f(sNullable: String?, aAny: Any) {
    if (sNullable == aAny) {
        takeString(aAny)
    }
}
