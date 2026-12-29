//! tests: J08040 escaped-characters
//! expect: none
//! verdict: javac 27.0.1.1 accept h=60a26597b5a44b65
// A string's length counts the characters its escapes stand for, so 76,800
// characters of source spelling 12,800 `\u0041` escapes are 12,800
// characters, well under a class file's limit, as an ANTLR serialized ATN is.
class SerializedAtn {
    static final String S0 = "\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041\u0041";
    static final String S1 = S0 + S0;
    static final String S2 = S1 + S1;
    static final String S3 = S2 + S2;
    static final String S4 = S3 + S3;
    static final String S5 = S4 + S4;
    static final String S6 = S5 + S5;
    static final String S7 = S6 + S6;
    static final String S8 = S7 + S7;
    static final String TABS = "\t\t\t\377\377\"\\";
}
