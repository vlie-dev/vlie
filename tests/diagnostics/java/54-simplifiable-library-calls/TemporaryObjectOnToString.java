//! enable: J54002
//! release: 11
//! verdict: javac 27.0.1.1 accept h=ecff8b0cdb4f0bf8
class TemporaryObjectOnToString {
    String text(int i) {
        return Integer.valueOf(i).toString(); //~ J54002 to-string
    }

    String created(long l) {
        return new Long(l).toString(); //~ J54002 to-string
    }

    String character(char c) {
        return Character.valueOf(c).toString(); //~ J54002 to-string
    }

    String widened(byte b) {
        return Integer.valueOf(b).toString(); //~ J54002 to-string
    }

    int compare(int a, int b) {
        return Integer.valueOf(a).compareTo(b); //~ J54002 compare-to
    }

    int compareBoxed(double a, Double b) {
        return Double.valueOf(a).compareTo(b); //~ J54002 compare-to
    }

    int compareCreated(long a, long b) {
        return new Long(a).compareTo(b); //~ J54002 compare-to
    }

    String flag(boolean b) {
        return Boolean.valueOf(b).toString(); //~ J54002 to-string
    }

    String small(short v) {
        return Short.valueOf(v).toString(); //~ J54002 to-string
    }

    String octet(byte v) {
        return Byte.valueOf(v).toString(); //~ J54002 to-string
    }

    String real(float v) {
        return Float.valueOf(v).toString(); //~ J54002 to-string
    }

    String decimal(double v) {
        return Double.valueOf(v).toString(); //~ J54002 to-string
    }

    int compareBoolean(boolean a, boolean b) {
        return Boolean.valueOf(a).compareTo(b); //~ J54002 compare-to
    }

    int compareByte(byte a, byte b) {
        return Byte.valueOf(a).compareTo(b); //~ J54002 compare-to
    }

    int compareShort(short a, short b) {
        return Short.valueOf(a).compareTo(b); //~ J54002 compare-to
    }

    int compareFloat(float a, float b) {
        return Float.valueOf(a).compareTo(b); //~ J54002 compare-to
    }

    int compareCharacter(char a, char b) {
        return Character.valueOf(a).compareTo(b); //~ J54002 compare-to
    }
}
