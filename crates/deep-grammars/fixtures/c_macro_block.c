/* a function-like macro that opens a block: TEST("name") { ... } */
#define TEST(name) if (name)

int run(int n)
{
    int seen = 0;
    TEST("count") {
        seen = n;
        TEST("nested") {
            seen++;
        }
    }
    return seen;
}
