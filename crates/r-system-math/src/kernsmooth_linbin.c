/* C translation of linbin.f from KernSmooth 2.23-27.
 * Copyright (C) 1995 M. P. Wand. Unlimited use and distribution.
 */
void rport_kernsmooth_linbin(const double *values, unsigned int length,
                           double lower, double upper, unsigned int count,
                           int truncate, double *bins)
{
    double delta = (upper - lower) / (count - 1);
    for (unsigned int i = 0; i < count; ++i)
        bins[i] = 0.0;
    for (unsigned int i = 0; i < length; ++i) {
        double location = (values[i] - lower) / delta + 1.0;
        if (location >= 1.0 && location < count) {
            unsigned int index = (unsigned int)location;
            double fraction = location - index;
            bins[index - 1] += 1.0 - fraction;
            bins[index] += fraction;
        } else if (!truncate) {
            bins[location < 1.0 ? 0 : count - 1] += 1.0;
        }
    }
}
