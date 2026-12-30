//! tests: J09001 static-call-through-raw-enum-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a4df451137cd6031
package p;
class Util {
    @SuppressWarnings("unchecked")
    static <T extends Enum> T nullSafe(Enum value, T defaultValue) {
        return value == null ? defaultValue : (T) T.valueOf(defaultValue.getClass(), value.toString());
    }
}
