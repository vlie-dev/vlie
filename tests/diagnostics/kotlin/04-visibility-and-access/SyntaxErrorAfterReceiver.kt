//! at: K01061@12:11 K04003@16:11 K01022@17:1 K04002@20:11 K01061@20:18 K04002@24:19 K04003@25:11
//! verdict: kotlinc 2.4.20 reject h=7e8f5c722ec2876a SYNTAX@12:11 INVISIBLE_SETTER@16:11 SYNTAX@16:18 INVISIBLE_REFERENCE@20:11 SYNTAX@20:18 INVISIBLE_REFERENCE@24:19 INVISIBLE_SETTER@25:11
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
