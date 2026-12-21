annotation class Ann

class C {
    fun foo() {
        class Local {
            @Ann
        }
    }

    @Ann
}

@Ann
