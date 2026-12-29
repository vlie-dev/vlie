fun f(b: Boolean) {
    throw b
       // ^ K23001 value-read-once
}
