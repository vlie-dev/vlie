//! tests: K04002 syntax-error-after-receiver
//! tests: K04003 syntax-error-after-receiver
//! at: K01061@14:11 K04003@18:11 K01022@19:1 K04002@22:11 K01061@22:18 K04002@26:19 K04003@27:11
//! verdict: kotlinc 2.4.20 reject h=7e8f5c722ec2876a SYNTAX@14:11 INVISIBLE_SETTER@18:11 SYNTAX@18:18 INVISIBLE_REFERENCE@22:11 SYNTAX@22:18 INVISIBLE_REFERENCE@26:19 INVISIBLE_SETTER@27:11
// The member a syntax error leaves out is reported once. A private member
// written in full is reported wherever the syntax error stands.
class Vault {
    private val secret = 1
    var level = 1
        private set
}

fun missingMember(vault: Vault) {
    vault.
}

fun missingValue(vault: Vault) {
    vault.level =
}

fun missingSelector(vault: Vault) {
    vault.secret.
}

fun unrelated(vault: Vault) {
    println(vault.secret)
    vault.level = 2
}
