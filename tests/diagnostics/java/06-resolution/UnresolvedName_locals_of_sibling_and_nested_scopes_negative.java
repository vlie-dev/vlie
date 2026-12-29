//! tests: J06004 locals-of-sibling-and-nested-scopes
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c4b398379af58ef8
class C {
    int f(boolean c) {
        int total = 0;
        {
            String x = "text";
            total += x.length();
        }
        {
            int x = 2;
            total += x + 1;
        }
        for (int i = 0; i < 2; i++) {
            total += i;
        }
        for (long i = 0; i < 2; i++) {
            total += (int) i;
        }
        Runnable r = () -> {
            String y = "lambda";
            System.out.println(y.length());
        };
        int y = 4;
        int v0 = y;
        int v1 = v0 + 1;
        int v2 = v1 + 1;
        int v3 = v2 + 1;
        int v4 = v3 + 1;
        int v5 = v4 + 1;
        int v6 = v5 + 1;
        int v7 = v6 + 1;
        {
            int deep = v0;
            {
                int deeper = deep + v7;
                total += deeper + y;
            }
        }
        return total + (c ? y : v0);
    }
}
