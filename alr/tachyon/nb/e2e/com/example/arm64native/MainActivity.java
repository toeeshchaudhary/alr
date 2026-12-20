package com.example.arm64native;
public class MainActivity {
    static { System.loadLibrary("hello"); }
    public native String stringFromJNI();
    public static void main(String[] a) {
        String s = new MainActivity().stringFromJNI();
        System.out.println("native said: " + s);
    }
}
