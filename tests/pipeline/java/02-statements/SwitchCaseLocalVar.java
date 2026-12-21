class SwitchCaseLocalVar {
    int test(int value) {
        switch (value) {
            case 1:
                int copy = value;
                return copy;
            default:
                return 0;
        }
    }
}
