//! tests: J22004 distinct-escape-values
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f1432d15e3964e54
class Whitespace {
    static boolean breaking(char c) {
        switch (c) {
            case '\0':
            case '\b':
            case '\t':
            case '\n':
            case '\013':
            case '\f':
            case '\r':
            case '\s':
            case '\377':
            case '\u0085':
            case '\uD800':
            case '\uDC00':
                return true;
            default:
                return false;
        }
    }
}
