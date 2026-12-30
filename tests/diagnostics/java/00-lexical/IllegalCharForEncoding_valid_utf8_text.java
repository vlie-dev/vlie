//! tests: J00033 valid-utf8-text
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f63a3f0624d000dd
class IllegalCharForEncodingValidUtf8 {
    String s = "café € 🌍";
    // naïve
}
