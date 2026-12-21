package com.example;

class LocalShadowing {
    int f;

    void test(int g) {
        int f2 = f;
        {
            int f = 2;
            int y = f;
        }
    }
}
