#include <fstream>
#include <iostream>
#include <sstream>
#include <vector>
#include "property_info_serializer/property_info_serializer.h"
using namespace android::properties;
int main(int argc, char** argv) {
  if (argc != 3) { std::cerr << "usage: propgen <property_contexts> <out_property_info>\n"; return 2; }
  std::ifstream in(argv[1]); std::stringstream ss; ss << in.rdbuf();
  std::vector<PropertyInfoEntry> entries; std::vector<std::string> errors;
  ParsePropertyInfoFile(ss.str(), true, &entries, &errors);
  if (!errors.empty()) { for (auto& e : errors) std::cerr << e << "\n"; return 1; }
  std::string out; std::string err;
  if (!BuildTrie(entries, "u:object_r:default_prop:s0", "string", &out, &err)) {
    std::cerr << "BuildTrie: " << err << "\n"; return 1;
  }
  std::ofstream f(argv[2], std::ios::binary); f.write(out.data(), out.size());
  std::cerr << "entries=" << entries.size() << " property_info bytes=" << out.size() << "\n";
  return 0;
}
