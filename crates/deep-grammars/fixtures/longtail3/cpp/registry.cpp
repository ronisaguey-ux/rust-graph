#include <string>
#include <vector>

namespace registry {

class Entry {
public:
    explicit Entry(std::string name) : name_(std::move(name)) {}

    const std::string &name() const { return name_; }

private:
    std::string name_;
};

std::vector<Entry> entries;

void add(const std::string &name)
{
    entries.push_back(Entry(name));
}

}
