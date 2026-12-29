//! tests: J00033 valid-utf8-text
//! expect: none
//! verdict: javac 25.0.5 accept h=f63a3f0624d000dd
class IllegalCharForEncodingValidUtf8 {
    String s = "café € 🌍";
    // naïve
}
