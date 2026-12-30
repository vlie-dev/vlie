//! enable: J54001
//! release: 11
//! verdict: javac 27.0.1.1 accept h=3280630399528757
class TemporaryObjectOnStringParse {
    int integer(String s) {
        return Integer.valueOf(s).intValue(); //~ J54001 string-parse
    }

    long longValue(String s) {
        return Long.valueOf(s).longValue(); //~ J54001 string-parse
    }

    double doubleValue(String s) {
        return Double.valueOf(s).doubleValue(); //~ J54001 string-parse
    }

    boolean booleanValue(String s) {
        return Boolean.valueOf(s).booleanValue(); //~ J54001 string-parse
    }

    short shortValue(String s) {
        return Short.valueOf(s).shortValue(); //~ J54001 string-parse
    }

    byte byteValue(String s) {
        return Byte.valueOf(s).byteValue(); //~ J54001 string-parse
    }

    float floatValue(String s) {
        return Float.valueOf(s).floatValue(); //~ J54001 string-parse
    }

    int created(String s) {
        return new Integer(s).intValue(); //~ J54001 string-parse
    }

    int radix(String s) {
        return Integer.valueOf(s, 16).intValue(); //~ J54001 string-parse-radix
    }

    boolean createdBoolean(String s) {
        return new Boolean(s).booleanValue(); //~ J54001 string-parse
    }

    byte createdByte(String s) {
        return new Byte(s).byteValue(); //~ J54001 string-parse
    }

    short createdShort(String s) {
        return new Short(s).shortValue(); //~ J54001 string-parse
    }

    long createdLong(String s) {
        return new Long(s).longValue(); //~ J54001 string-parse
    }

    float createdFloat(String s) {
        return new Float(s).floatValue(); //~ J54001 string-parse
    }

    double createdDouble(String s) {
        return new Double(s).doubleValue(); //~ J54001 string-parse
    }

    long radixLong(String s) {
        return Long.valueOf(s, 8).longValue(); //~ J54001 string-parse-radix
    }

    short radixShort(String s) {
        return Short.valueOf(s, 8).shortValue(); //~ J54001 string-parse-radix
    }

    byte radixByte(String s) {
        return Byte.valueOf(s, 8).byteValue(); //~ J54001 string-parse-radix
    }
}
