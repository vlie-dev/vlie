//! expect: none
//! verdict: javac 27.0.1.1 accept h=ec2a6b65e7ac78cd
class ControlFlow {
    int max(int x, int y) {
        if (x > y) {
            return x;
        } else {
            return y;
        }
    }

    void throwAlways() {
        throw new RuntimeException("err");
    }

    String concat(String a, String b) {
        return a + b;
    }
}
