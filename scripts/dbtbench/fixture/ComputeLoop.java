/*
 * ComputeLoop.java — Deterministic compute benchmark with no I/O except final checksum println.
 * Two workloads selectable by argument: 'int' and 'float'.
 * Run: java ComputeLoop int   | java ComputeLoop float
 */

public class ComputeLoop {

    // Fixed array sizes: several million iterations.
    // int workload: long integer hash/loop over fixed array with shift/add/xor/multiply.
    // float workload: float[] multiply-add accumulation over fixed array.

    static final int DEFAULT_ITER = 5_000_000;

    // int array for the 'int' workload
    static final int[] INT_ARR = new int[1000];
    // float array for the 'float' workload
    static final float[] FLOAT_ARR = new float[1000];

    static {
        // Initialize with fixed constants — no Random, deterministic every time.
        for (int i = 0; i < INT_ARR.length; i++) {
            INT_ARR[i] = i * 0x12345677 ^ (i * 0x7BB8);
            FLOAT_ARR[i] = (float)(i * 0x12345677L ^ (i * 0x7BB8L)) / (float)Integer.MAX_VALUE;
        }
    }

    public static void main(String[] args) throws Exception {
        String mode = args.length > 0 ? args[0] : "int";
        if (!mode.equals("int") && !mode.equals("float")) {
            System.err.println("Usage: java ComputeLoop [int|float]");
            System.exit(1);
        }

        int iters = DEFAULT_ITER;
        if (args.length > 1) {
            try { iters = Integer.parseInt(args[1]); } catch (NumberFormatException ignored) {}
        }
        long checksum = 0L;
        if (mode.equals("int")) {
            // Long integer hash/loop: shift/add/xor/multiply mixing
            for (int k = 0; k < iters; k++) {
                int idx = k % INT_ARR.length;
                long v = INT_ARR[idx];
                // Mix: shift, add, xor, multiply
                v = (v << 7) | (v >>> (64 - 7)); // shift
                v += (long)INT_ARR[(idx + 1) % INT_ARR.length]; // add
                v ^= (v >> 13); // xor
                v *= 0x5BD1ECE5L + k; // multiply (FNV-ish constant + iteration)
                checksum ^= v;
            }
        } else {
            // Float multiply-add accumulation loop
            for (int k = 0; k < iters; k++) {
                int idx = k % FLOAT_ARR.length;
                float sum = 0.0f;
                for (int j = 0; j < 4; j++) {
                    sum += FLOAT_ARR[(idx + j) % FLOAT_ARR.length];
                }
                checksum ^= Double.doubleToLongBits(sum);
            }
        }

        // Single final println of checksum — the only I/O.
        // Using Long.toHexString for a stable, human-readable stable checksum format.
        System.out.println("checksum=" + Long.toHexString(checksum));
    }
}