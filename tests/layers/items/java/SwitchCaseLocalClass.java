class SwitchCaseLocalClass {
    void test(int value) {
        switch (value) {
            case 0:
                final int k;
                k = 12;
                class Local {
                    int j = k;
                }
                Object o = new Local();
            case 1:
                break;
        }
    }
}
