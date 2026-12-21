interface A : B
       // ^ K13001

interface B : C
       // ^ K13001

interface C : A
       // ^ K13001
