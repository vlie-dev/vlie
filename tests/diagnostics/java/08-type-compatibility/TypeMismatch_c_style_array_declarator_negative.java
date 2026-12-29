//! tests: J08001 c-style-array-declarator
//! expect: none
//! verdict: javac 27.0.1.1 accept h=adec93ac4792a97b
class Declarators {
    private int cstyle[] = new int[0];
    int[] mixed[] = new int[2][2];
    int deep[][][] = new int[3][3][3];
    static String names[] = {"a"};
    int plain, extra[] = new int[1];

    int read(String args[]) {
        int local[] = new int[1];
        String first = args[0] + names[0];
        return cstyle[0] + local[0] + mixed[0][0] + deep[0][0][0] + extra[0] + plain
                + sizes()[0] + first.length();
    }

    int sizes()[] {
        return new int[0];
    }
}
