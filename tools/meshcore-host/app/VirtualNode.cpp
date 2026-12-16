#include "VirtualNode.h"
#include "portable.h"
#include <ctime>
#include <cstdio>
#include <cerrno>
#include <algorithm>
#include <cctype>
#include <fstream>
#include <sstream>
#include <set>
#include <SHA256.h>

#define SEND_TIMEOUT_BASE_MILLIS          500
#define FLOOD_SEND_TIMEOUT_FACTOR         16.0f
#define DIRECT_SEND_PERHOP_FACTOR         6.0f
#define DIRECT_SEND_PERHOP_EXTRA_MILLIS   250

#define PUBLIC_GROUP_PSK  "izOH6cXN6mrJ5e26oRXNcg=="

uint32_t SystemRTC::getCurrentTime() { return (uint32_t)time(nullptr); }

void SystemRNG::random(uint8_t* dest, size_t sz) {
  if (!portable::randomBytes(dest, sz)) {
    std::abort();
  }
}

static const char* typeName(uint8_t type) {
  if (type == ADV_TYPE_CHAT) return "Chat";
  if (type == ADV_TYPE_REPEATER) return "Repeater";
  if (type == ADV_TYPE_ROOM) return "Room";
  if (type == ADV_TYPE_SENSOR) return "Sensor";
  return "??";
}

static std::string ts() {
  time_t t = time(nullptr); char b[16];
  strftime(b, sizeof(b), "%H:%M:%S", localtime(&t));
  return b;
}

// ------------------------------------------------------------ persistence
// same on-disk record layout as simple_secure_chat's /contacts file

void VirtualNode::loadContacts() {
  FILE* f = fopen(path("contacts").c_str(), "rb");
  if (!f) return;
  for (;;) {
    ContactInfo c; memset(&c, 0, sizeof(c));
    uint8_t pub_key[32], unused; uint32_t reserved;
    bool ok = fread(pub_key, 1, 32, f) == 32;
    ok = ok && fread(c.name, 1, 32, f) == 32;
    ok = ok && fread(&c.type, 1, 1, f) == 1;
    ok = ok && fread(&c.flags, 1, 1, f) == 1;
    ok = ok && fread(&unused, 1, 1, f) == 1;
    ok = ok && fread(&reserved, 1, 4, f) == 4;
    ok = ok && fread(&c.out_path_len, 1, 1, f) == 1;
    ok = ok && fread(&c.last_advert_timestamp, 1, 4, f) == 4;
    ok = ok && fread(c.out_path, 1, 64, f) == 64;
    if (!ok) break;
    c.id = mesh::Identity(pub_key);
    if (!addContact(c)) break;
  }
  fclose(f);
}

void VirtualNode::saveContacts() {
  FILE* f = fopen(path("contacts").c_str(), "wb");
  if (!f) return;
  ContactsIterator iter = startContactsIterator();
  ContactInfo c; uint8_t unused = 0; uint32_t reserved = 0;
  while (iter.hasNext(this, c)) {
    fwrite(c.id.pub_key, 1, 32, f);
    fwrite(c.name, 1, 32, f);
    fwrite(&c.type, 1, 1, f);
    fwrite(&c.flags, 1, 1, f);
    fwrite(&unused, 1, 1, f);
    fwrite(&reserved, 1, 4, f);
    fwrite(&c.out_path_len, 1, 1, f);
    fwrite(&c.last_advert_timestamp, 1, 4, f);
    fwrite(c.out_path, 1, 64, f);
  }
  fclose(f);
}

void VirtualNode::savePrefs() {
  FILE* f = fopen(path("node_prefs").c_str(), "wb");
  if (f) { fwrite(&_prefs, sizeof(_prefs), 1, f); fclose(f); }
}

// Writes through a temporary file, so there is always a whole identity on disk.
bool VirtualNode::saveIdentity(mesh::LocalIdentity& identity) {
  uint8_t buf[128]; size_t n = identity.writeTo(buf, sizeof(buf));
  const auto temporary = path(("identity.new." + std::to_string(portable::processId())).c_str());
  FILE* f = fopen(temporary.c_str(), "wb");
  if (!f) return false;
  const bool saved = n == PRV_KEY_SIZE + PUB_KEY_SIZE && fwrite(buf, 1, n, f) == n
    && fflush(f) == 0 && portable::syncFile(f);
  const bool closed = fclose(f) == 0;
  if (!saved || !closed || !portable::replaceFile(temporary.c_str(), path("identity").c_str())) {
    remove(temporary.c_str());
    return false;
  }
  return true;
}

std::string VirtualNode::importIdentity(const std::string& request, const std::function<bool(const uint8_t*)>& taken, unsigned& added) {
  std::istringstream lines(request);
  std::string hex;
  uint8_t prv[PRV_KEY_SIZE];
  if (!(lines >> hex) || hex.size() != PRV_KEY_SIZE * 2 || !mesh::Utils::fromHex(prv, PRV_KEY_SIZE, hex.c_str())
      || !mesh::LocalIdentity::validatePrivateKey(prv)) {
    return "That is not a valid MeshCore private key.";
  }
  mesh::LocalIdentity imported;
  imported.readFrom(prv, PRV_KEY_SIZE);   // derives the public key
  if (taken(imported.pub_key)) return "Another account on this server already uses that MeshCore key.";

  if (memcmp(imported.pub_key, self_id.pub_key, PUB_KEY_SIZE) != 0) {
    mesh::LocalIdentity previous = self_id;
    uint8_t buf[128]; const size_t n = previous.writeTo(buf, sizeof(buf));
    FILE* backup = fopen(path("identity.previous").c_str(), "wb");
    const bool kept = backup && fwrite(buf, 1, n, backup) == n;
    if (backup) fclose(backup);
    if (!kept || !saveIdentity(imported)) return "The new key could not be saved.";
    self_id = imported;
    saveContacts();
    resetContacts();     // the shared secrets belong to the old key
    loadContacts();
  }

  added = 0;
  std::string key, name_hex;
  unsigned type = 0, flags = 0;
  std::string line;
  while (std::getline(lines, line)) {
    std::istringstream record(line);
    if (!(record >> key >> type >> flags)) continue;
    name_hex.clear();
    record >> name_hex;
    ContactInfo contact; memset(&contact, 0, sizeof(contact));
    uint8_t pub[PUB_KEY_SIZE];
    if (key.size() != PUB_KEY_SIZE * 2 || !mesh::Utils::fromHex(pub, PUB_KEY_SIZE, key.c_str())) continue;
    if (memcmp(pub, self_id.pub_key, PUB_KEY_SIZE) == 0 || lookupContactByPubKey(pub, PUB_KEY_SIZE)) continue;
    contact.id = mesh::Identity(pub);
    const size_t length = name_hex.size() / 2;
    if (length && length < sizeof(contact.name) && !mesh::Utils::fromHex(reinterpret_cast<uint8_t*>(contact.name), length, name_hex.c_str())) continue;
    contact.type = (uint8_t)type;
    contact.flags = (uint8_t)flags;
    contact.out_path_len = OUT_PATH_UNKNOWN;
    if (!addContact(contact)) break;
    ++added;
  }
  saveContacts();
  publishNodes();
  return "";
}

bool VirtualNode::begin(const std::string& data_dir, const char* default_name, bool service) {
  _dir = data_dir;
  _service = service;
  if (!portable::makeDirectory(_dir.c_str())) return false;
  BaseChatMesh::begin();

  // identity: stored with the official LocalIdentity serialiser
  bool have_id = false;
  if (FILE* f = fopen(path("identity").c_str(), "rb")) {
    uint8_t buf[128]; size_t n = fread(buf, 1, sizeof(buf), f); fclose(f);
    if (n != PRV_KEY_SIZE + PUB_KEY_SIZE) return false;
    self_id.readFrom(buf, n);
    have_id = true;
  } else if (errno != ENOENT) {
    return false;
  }
  if (!have_id) {
    self_id = mesh::LocalIdentity(getRNG());
    int count = 0;
    while (count < 10 && (self_id.pub_key[0] == 0x00 || self_id.pub_key[0] == 0xFF)) {  // reserved id hashes
      self_id = mesh::LocalIdentity(getRNG()); count++;
    }
    if (!saveIdentity(self_id)) return false;
  }

  if (FILE* f = fopen(path("node_prefs").c_str(), "rb")) { fread(&_prefs, sizeof(_prefs), 1, f); fclose(f); }
  if (!_prefs.node_name[0]) {
    StrHelper::strncpy(_prefs.node_name, default_name, sizeof(_prefs.node_name));
    if (_prefs.airtime_factor <= 0) _prefs.airtime_factor = 1.0;
    savePrefs();
  }

  loadContacts();
  _public = addChannel("Public", PUBLIC_GROUP_PSK);
  return true;
}

// ------------------------------------------------------------ mesh callbacks

void VirtualNode::onDiscoveredContact(ContactInfo& contact, bool is_new, uint8_t path_len, const uint8_t* path) {
  printf("%s [%s] ADVERT %s: %s (%s), hops=%d\n", ts().c_str(), tag(), is_new ? "new" : "upd",
         contact.name, typeName(contact.type), path_len & 63);
  saveContacts();
}

void VirtualNode::onContactPathUpdated(const ContactInfo& contact) {
  printf("%s [%s] PATH to %s, path_len=%d\n", ts().c_str(), tag(), contact.name, (int)contact.out_path_len);
  saveContacts();
}

namespace {
// The hash of repeater number `index` on the packet's path (1 to 3 bytes).
uint32_t pathHash(const mesh::Packet* pkt, unsigned index) {
  const unsigned size = pkt->getPathHashSize();
  uint32_t hash = 0;
  for (unsigned i = 0; i < size; ++i) hash = hash << 8 | pkt->path[index * size + i];
  return hash;
}

std::string hashText(uint32_t hash, unsigned size) {
  char text[9];
  snprintf(text, sizeof(text), "%0*x", static_cast<int>(size * 2), static_cast<unsigned>(hash));
  return text;
}

// How a received packet travelled: "<F|D> <snr> <path>". A flooded packet carries the repeaters it
// passed; a directly routed one has used its path up on the way, so there is none ("-").
std::string receivedRoute(mesh::Packet* pkt) {
  char head[24];
  snprintf(head, sizeof(head), "%c %.1f ", pkt->isRouteDirect() ? 'D' : 'F', pkt->getSNR());
  std::string route = head;
  const unsigned count = pkt->isRouteDirect() ? 0 : pkt->getPathHashCount();
  if (count == 0) return route + "-";
  for (unsigned i = 0; i < count; ++i) route += (i ? "," : "") + hashText(pathHash(pkt, i), pkt->getPathHashSize());
  return route;
}
}  // namespace

ContactInfo* VirtualNode::processAck(const uint8_t* data) {
  for (auto& sent : _sent) {
    if (sent.ack && !sent.delivered && memcmp(data, &sent.ack, 4) == 0) { sent.delivered = true; _sentDirty = true; }
  }
  if (expected_ack_crc && memcmp(data, &expected_ack_crc, 4) == 0) {
    printf("%s [%s] Got ACK! (round trip: %lu ms)\n", ts().c_str(), tag(), _ms->getMillis() - last_msg_sent);
    expected_ack_crc = 0;
  }
  return NULL;
}

void VirtualNode::onMessageRecv(const ContactInfo& from, mesh::Packet* pkt, uint32_t sender_timestamp, const char* text) {
  printf("%s [%s] MSG (%s) from %s: %s\n", ts().c_str(), tag(), pkt->isRouteDirect() ? "DIRECT" : "FLOOD", from.name, text);
  fflush(stdout);
  char hex[PUB_KEY_SIZE * 2 + 1];
  mesh::Utils::toHex(hex, from.id.pub_key, PUB_KEY_SIZE);
  std::string key(hex);
  std::transform(key.begin(), key.end(), key.begin(), [](unsigned char c) { return static_cast<char>(std::tolower(c)); });
  logMessage("direct-" + key, false, sender_timestamp, text, std::string(), receivedRoute(pkt));
}

void VirtualNode::onChannelMessageRecv(const mesh::GroupChannel& channel, mesh::Packet* pkt, uint32_t timestamp, const char* text) {
  printf("%s [%s] PUBLIC (%s, hops %d): %s\n", ts().c_str(), tag(), pkt->isRouteDirect() ? "direct" : "flood",
         pkt->getPathHashCount(), text);
  fflush(stdout);
  const std::string conversation = conversationOf(channel);
  if (conversation.empty()) return;
  logMessage(conversation, false, timestamp, text, receivedArea(pkt), receivedRoute(pkt));
}

// The conversation a group channel belongs to: "public", "channel-<name>", or empty if it is not ours.
std::string VirtualNode::conversationOf(const mesh::GroupChannel& channel) {
  if (_public && memcmp(channel.secret, _public->channel.secret, sizeof(channel.secret)) == 0) return "public";
  for (int index = 1; index < MAX_GROUP_CHANNELS; ++index) {
    ChannelDetails details{};
    if (getChannel(index, details) && details.name[0] && memcmp(channel.secret, details.channel.secret, sizeof(channel.secret)) == 0) {
      return std::string("channel-") + details.name;
    }
  }
  return std::string();
}

// The area a received packet was sent to: "-" without a transport code, the name of the first known
// area whose code matches, otherwise "?". Known: the built-in Danish names, the radio.txt regions and
// the areas in scopes.txt. Only names can be recognised, so an unlisted area shows as "?".
std::string VirtualNode::receivedArea(const mesh::Packet* pkt) const {
  if (!pkt->hasTransportCodes()) return "-";
  std::set<std::string> known = {"dk", "nordjylland", "midtjylland", "syddanmark", "sjaelland", "hovedstaden"};
  for (const auto& region : _radioRegions) known.insert(region);
  for (const auto& entry : _scopes) known.insert(entry.second);
  for (const auto& name : known) {
    std::array<uint8_t, 16> key;
    if (regionKey(name, key) && transportCode(pkt, key) == pkt->transport_codes[0]) return name;
  }
  return "?";
}

void VirtualNode::logMessage(const std::string& conversation, bool outgoing, uint32_t timestamp, const char* message, const std::string& area,
                             const std::string& route) {
  if (!_service) return;
  const size_t length = strnlen(message, MAX_TEXT_LEN);
  char encoded[MAX_TEXT_LEN * 2 + 1];
  mesh::Utils::toHex(encoded, reinterpret_cast<const uint8_t*>(message), length);
  if (FILE* out = fopen(path((conversation + "-history.txt").c_str()).c_str(), "ab")) {
    // "<in|out> <time> <hex> [<area> [<F|D> <snr> <path>]]"; the area is "-" for none and "?" for a tag that is not known.
    if (area.empty() && route.empty()) fprintf(out, "%s %u %s\n", outgoing ? "out" : "in", timestamp, encoded);
    else fprintf(out, "%s %u %s %s%s%s\n", outgoing ? "out" : "in", timestamp, encoded, area.empty() ? "-" : area.c_str(),
                 route.empty() ? "" : " ", route.c_str());
    fclose(out);
  }
}

void VirtualNode::reloadChannels() {
  std::ifstream file(path("channels.txt"), std::ios::binary);
  const std::string config((std::istreambuf_iterator<char>(file)), std::istreambuf_iterator<char>());
  if (config == _channelConfig) return;
  _channelConfig = config;
  std::istringstream records(config);
  int index = 1;
  std::string name, key;
  while (index < MAX_GROUP_CHANNELS && records >> name >> key) {
    ChannelDetails details{};
    if (name.size() > 24 || !mesh::Utils::fromHex(details.channel.secret, 16, key.c_str())) continue;
    StrHelper::strncpy(details.name, name.c_str(), sizeof(details.name));
    setChannel(index++, details);
  }
  for (; index < MAX_GROUP_CHANNELS; ++index) setChannel(index, ChannelDetails{});
}

// radio.txt: "<path hash size 1-3> <region>[,<region>...]" (the regions part may be empty). Each region
// becomes the MeshCore hashtag region key, SHA-256 of "#name" cut to 16 bytes, like a repeater's "region put".
void VirtualNode::reloadRadio() {
  std::ifstream file(path("radio.txt"), std::ios::binary);
  const std::string config((std::istreambuf_iterator<char>(file)), std::istreambuf_iterator<char>());
  if (config == _radioConfig) return;
  _radioConfig = config;
  std::istringstream record(config);
  int size = 1;
  std::string regions;
  record >> size >> regions;
  _hashSize = (size >= 1 && size <= 3) ? (uint8_t)size : 1;
  _scopeKeys.clear();
  _radioRegions.clear();
  std::istringstream list(regions);
  std::string region;
  while (_scopeKeys.size() < 8 && std::getline(list, region, ',')) {
    if (!region.empty() && region[0] == '#') region.erase(0, 1);
    std::array<uint8_t, 16> key;
    if (!regionKey(region, key)) continue;
    _scopeKeys.push_back(key);
    _radioRegions.push_back(region);
  }
  printf("[%s] radio: path hash %u byte(s), %u scope(s)\n", tag(), _hashSize, (unsigned)_scopeKeys.size());
}

// The MeshCore region key: SHA-256 of "#name" cut to 16 bytes. False for a name that cannot be used.
bool VirtualNode::regionKey(const std::string& region, std::array<uint8_t, 16>& key) {
  if (region.empty() || region.size() > 30) return false;
  const std::string tagged = "#" + region;
  SHA256 sha;
  uint8_t digest[32];
  sha.update(tagged.data(), tagged.size());
  sha.finalize(digest, sizeof(digest));
  memcpy(key.data(), digest, key.size());
  return true;
}

// The transport code of a packet for a region key (HMAC-SHA256 of the payload type and payload, as
// MeshCore's TransportKey::calcTransportCode); codes 0000 and FFFF are reserved.
uint16_t VirtualNode::transportCode(const mesh::Packet* pkt, const std::array<uint8_t, 16>& key) {
  uint16_t code = 0;
  SHA256 sha;
  sha.resetHMAC(key.data(), key.size());
  const uint8_t type = pkt->getPayloadType();
  sha.update(&type, 1);
  sha.update(pkt->payload, pkt->payload_len);
  sha.finalizeHMAC(key.data(), key.size(), &code, 2);
  if (code == 0) code++;
  else if (code == 0xFFFF) code--;
  return code;
}

// scopes.txt: "<conversation> <region>" per line. Re-read like radio.txt; a line that does not parse is ignored.
void VirtualNode::reloadScopes() {
  std::ifstream file(path("scopes.txt"), std::ios::binary);
  const std::string config((std::istreambuf_iterator<char>(file)), std::istreambuf_iterator<char>());
  if (config == _scopesConfig) return;
  _scopesConfig = config;
  _scopes.clear();
  std::istringstream lines(config);
  std::string line;
  while (std::getline(lines, line)) {
    std::istringstream fields(line);
    std::string conversation, region, extra;
    if (!(fields >> conversation >> region) || (fields >> extra)) continue;
    if (!region.empty() && region[0] == '#') region.erase(0, 1);
    std::array<uint8_t, 16> key;
    if (regionKey(region, key)) _scopes[conversation] = region;
  }
  printf("[%s] scopes: %u conversation(s) with an area\n", tag(), (unsigned)_scopes.size());
}

// The area of a conversation: its scopes.txt entry, or empty.
std::string VirtualNode::areaOf(const std::string& conversation) const {
  const auto found = _scopes.find(conversation);
  return found == _scopes.end() ? std::string() : found->second;
}

// Exactly one copy, with the transport code of the given region.
void VirtualNode::floodScoped(mesh::Packet* pkt, const std::string& region, uint32_t delay_millis) {
  std::array<uint8_t, 16> key;
  if (!regionKey(region, key)) { floodOut(pkt, delay_millis); return; }
  uint16_t codes[2] = {transportCode(pkt, key), 0};
  sendFlood(pkt, codes, delay_millis, _hashSize);
}

// Every flood goes out with the configured path hash size. With scopes set it goes out once per
// region, each copy with that region's transport code (HMAC-SHA256 of the payload type and payload,
// as MeshCore's own companion computes it). A packet carries only one code, so a list means copies;
// repeaters drop the later copies of a packet they already passed on.
void VirtualNode::floodOut(mesh::Packet* pkt, uint32_t delay_millis) {
  if (_scopeKeys.empty()) { sendFlood(pkt, delay_millis, _hashSize); return; }
  for (size_t i = 0; i < _scopeKeys.size(); ++i) {
    const bool last = i + 1 == _scopeKeys.size();
    mesh::Packet* out = pkt;
    if (!last) {
      out = obtainNewPacket();
      if (!out) continue;
      *out = *pkt;
    }
    uint16_t codes[2] = {transportCode(out, _scopeKeys[i]), 0};
    sendFlood(out, codes, delay_millis + i * 400, _hashSize);
  }
}

bool VirtualNode::sendNamedChannel(const std::string& name, const char* message) {
  for (int index = 1; index < MAX_GROUP_CHANNELS; ++index) {
    ChannelDetails details{};
    if (getChannel(index, details) && name == details.name) return sendChannelMessage(details, "channel-" + name, message);
  }
  return false;
}

bool VirtualNode::sendPublic(const char* message) {
  return _public && sendChannelMessage(*_public, "public", message);
}

bool VirtualNode::sendChannelMessage(const ChannelDetails& details, const std::string& conversation, const char* message) {
  uint8_t temp[5 + MAX_TEXT_LEN + 1];
  const uint32_t timestamp = getRTCClock()->getCurrentTime();
  memcpy(temp, &timestamp, 4);
  temp[4] = 0;
  snprintf(reinterpret_cast<char*>(&temp[5]), MAX_TEXT_LEN + 1, "%s: %s", _prefs.node_name, message);
  const size_t length = strlen(reinterpret_cast<const char*>(&temp[5]));
  auto packet = createGroupDatagram(PAYLOAD_TYPE_GRP_TXT, details.channel, temp, 5 + length);
  if (!packet) return false;
  Sent sent;
  sent.conversation = conversation;
  sent.timestamp = timestamp;
  packet->calculatePacketHash(sent.hash);
  sent.tracksHash = true;
  // The channel's own area (one copy), else the radio.txt behaviour. The history line records the area
  // used: "-" for none, or when radio.txt sends several copies.
  std::string area = areaOf(conversation);
  if (!area.empty()) floodScoped(packet, area);
  else {
    floodOut(packet);
    area = _radioRegions.size() == 1 ? _radioRegions[0] : "-";
  }
  trackSent(sent);
  logMessage(conversation, true, timestamp, message, area);
  return true;
}

void VirtualNode::sendDirect(const std::string& contact, const char* message) {
  uint8_t key[PUB_KEY_SIZE];
  if (contact.size() != 2 * PUB_KEY_SIZE || !mesh::Utils::fromHex(key, PUB_KEY_SIZE, contact.c_str())) return;
  const auto conversation = "direct-" + contact;
  const auto errorFile = path((conversation + "-error.txt").c_str());
  const auto fail = [&](const char* error) {
    if (FILE* file = fopen(errorFile.c_str(), "wb")) { fputs(error, file); fclose(file); }
  };
  const ContactInfo* recipient = lookupContactByPubKey(key, PUB_KEY_SIZE);
  if (!recipient) {
    fail("Contact is unknown. Ask the contact to announce before sending.");
    return;
  }
  const uint32_t timestamp = getRTCClock()->getCurrentTime();
  uint32_t ack, timeout;
  if (sendMessage(*recipient, timestamp, 0, message, ack, timeout) == MSG_SEND_FAILED) {
    fail("Could not queue the direct message on the radio.");
    return;
  }
  remove(errorFile.c_str());
  Sent sent;
  sent.conversation = conversation;
  sent.timestamp = timestamp;
  sent.ack = ack;
  trackSent(sent);
  logMessage(conversation, true, timestamp, message);
}

void VirtualNode::trackSent(const Sent& sent) {
  if (!_service) return;
  if (_sent.size() >= 40) _sent.erase(_sent.begin());
  _sent.push_back(sent);
  _sentDirty = true;
}

// A repeater passing on our own channel message sends it again with its id on the path:
// every different repeater heard counts once.
void VirtualNode::logRx(mesh::Packet* packet, int, float) {
  if (_service && _repeaterPending) {
    printf("%s [%s] RX while logging in: type %d, %s, path %d, snr %.1f\n", ts().c_str(), tag(), packet->getPayloadType(),
           packet->isRouteDirect() ? "direct" : "flood", (int)packet->getPathHashCount(), packet->getSNR());
  }
  if (!_service || _sent.empty()) return;
  uint8_t hash[MAX_HASH_SIZE];
  packet->calculatePacketHash(hash);
  const uint8_t count = packet->getPathHashCount();
  if (count == 0) return;
  const uint32_t repeater = pathHash(packet, count - 1) | static_cast<uint32_t>(packet->getPathHashSize()) << 24;
  for (auto& sent : _sent) {
    if (!sent.tracksHash || memcmp(sent.hash, hash, MAX_HASH_SIZE) != 0) continue;
    bool known = false;
    for (unsigned i = 0; i < sent.seenCount; ++i) known = known || sent.seen[i] == repeater;
    if (known) return;
    if (sent.seenCount < sizeof(sent.seen) / sizeof(sent.seen[0])) sent.seen[sent.seenCount++] = repeater;
    sent.repeats++;
    if (packet->getSNR() > sent.snr) sent.snr = packet->getSNR();
    _sentDirty = true;
    return;
  }
}

void VirtualNode::publishSent() {
  std::vector<std::string> done;
  for (const auto& first : _sent) {
    if (std::find(done.begin(), done.end(), first.conversation) != done.end()) continue;
    done.push_back(first.conversation);
    const auto temporary = path((first.conversation + "-heard.new").c_str());
    FILE* output = fopen(temporary.c_str(), "wb");
    if (!output) continue;
    for (const auto& sent : _sent) {
      if (sent.conversation != first.conversation) continue;
      // "<time> <repeaters that passed it on> <best SNR> <acknowledged> [<their hashes>]"
      fprintf(output, "%u %u %.1f %d", sent.timestamp, sent.repeats, sent.snr, sent.delivered ? 1 : 0);
      for (unsigned i = 0; i < sent.seenCount; ++i) fprintf(output, "%c%s", i ? ',' : ' ', hashText(sent.seen[i] & 0xffffff, sent.seen[i] >> 24).c_str());
      fprintf(output, "\n");
    }
    if (fclose(output) == 0) portable::replaceFile(temporary.c_str(), path((first.conversation + "-heard.txt").c_str()).c_str());
  }
  _sentDirty = false;
  _sentPublishedAt = millis();
}

static std::string contactKey(const ContactInfo& contact) {
  char hex[PUB_KEY_SIZE * 2 + 1];
  mesh::Utils::toHex(hex, contact.id.pub_key, PUB_KEY_SIZE);
  std::string key(hex);
  std::transform(key.begin(), key.end(), key.begin(), [](unsigned char c) { return static_cast<char>(std::tolower(c)); });
  return key;
}

void VirtualNode::publishRepeater(const std::string& key, const char* text) {
  if (FILE* seq = fopen(path(("repeater-" + key + ".seq").c_str()).c_str(), "wb")) { fprintf(seq, "%u", ++_repeaterSeq); fclose(seq); }
  const auto name = path(("repeater-" + key + ".txt").c_str());
  const auto temporary = name + ".new";
  if (FILE* file = fopen(temporary.c_str(), "wb")) {
    fwrite(text, 1, strnlen(text, MAX_TEXT_LEN), file);
    if (fclose(file) == 0) portable::replaceFile(temporary.c_str(), name.c_str());
  }
}

void VirtualNode::repeaterRequest(bool login, const std::string& key, const char* value) {
  uint8_t bytes[PUB_KEY_SIZE];
  if (key.size() != 2 * PUB_KEY_SIZE || !std::all_of(key.begin(), key.end(), [](unsigned char c) { return std::isxdigit(c); }) ||
      !mesh::Utils::fromHex(bytes, PUB_KEY_SIZE, key.c_str())) return;
  const ContactInfo* contact = lookupContactByPubKey(bytes, PUB_KEY_SIZE);
  if (!contact) {
    // Heard in a scan (or an advert that made no contact): add it, so a login can be sent. A login
    // needs only the public key; the path is found by flooding the first request.
    for (const auto& heard : _heard) {
      if (memcmp(heard.pub_key, bytes, PUB_KEY_SIZE) != 0) continue;
      if (heard.type != ADV_TYPE_REPEATER && heard.type != ADV_TYPE_ROOM) break;
      ContactInfo added{};
      added.id = mesh::Identity(bytes);
      StrHelper::strncpy(added.name, heard.name[0] ? heard.name : key.substr(0, 8).c_str(), sizeof(added.name));
      added.type = heard.type;
      // A neighbour heard directly (a scan answer) is reached with an empty path; anything else by flood.
      added.out_path_len = heard.hops == 0 ? 0 : OUT_PATH_UNKNOWN;
      added.lastmod = getRTCClock()->getCurrentTime();
      if (addContact(added)) { saveContacts(); contact = lookupContactByPubKey(bytes, PUB_KEY_SIZE); }
      break;
    }
  }
  if (!contact || (contact->type != ADV_TYPE_REPEATER && contact->type != ADV_TYPE_ROOM)) {
    publishRepeater(key, "This node has not been heard yet. Run Scan now (or wait for its advert), then log in.");
    return;
  }
  uint32_t timeout = 0;
  if (login) {
    if (!_repeaterKey.empty() && _repeaterKey != key) publishRepeater(_repeaterKey, "Login required.");
    _repeaterKey = key;
    _repeaterAdmin = false;
    _repeaterPending = sendLogin(*contact, value, timeout) != MSG_SEND_FAILED;
    printf("%s [%s] login sent to %s (%s, %zu characters), waiting %lu ms\n", ts().c_str(), tag(), contact->name,
           contact->out_path_len == OUT_PATH_UNKNOWN ? "flood" : "direct", strlen(value), (unsigned long)timeout);
    _repeaterDeadline = millis() + timeout;
    publishRepeater(key, _repeaterPending ? "Waiting for repeater login..." : "Could not send login.");
  } else if (!_repeaterAdmin || _repeaterKey != key || static_cast<long>(millis() - _repeaterDeadline) >= 0) {
    publishRepeater(key, "Administrator login required.");
  } else {
    const auto timestamp = getRTCClock()->getCurrentTimeUnique();
    const auto result = sendCommandData(*contact, timestamp, 0, TXT_TYPE_CLI_DATA, value, timeout);
    publishRepeater(key, result == MSG_SEND_FAILED ? "Could not send command." : "Waiting for repeater response...");
  }
}

// ---- binary requests: status, telemetry, access list
static std::string lppText(const uint8_t* d, size_t n) {
  // Cayenne LPP as MeshCore sensors send it: channel, type, value. One "<channel> <label> <value>" line each.
  std::string out;
  char line[96];
  size_t i = 0;
  const auto s16 = [&](size_t at) { return (int16_t)(d[at] << 8 | d[at + 1]); };
  const auto u16 = [&](size_t at) { return (uint16_t)(d[at] << 8 | d[at + 1]); };
  const auto s24 = [&](size_t at) { int32_t v = d[at] << 16 | d[at + 1] << 8 | d[at + 2]; return (v & 0x800000) ? v - 0x1000000 : v; };
  const auto u32 = [&](size_t at) { return (uint32_t)d[at] << 24 | (uint32_t)d[at + 1] << 16 | (uint32_t)d[at + 2] << 8 | d[at + 3]; };
  while (i + 2 <= n) {
    const uint8_t channel = d[i], type = d[i + 1];
    i += 2;
    size_t need = 0;
    switch (type) {
      case 0: case 1: case 102: case 104: case 120: case 142: need = 1; break;
      case 2: case 3: case 101: case 103: case 115: case 116: case 117: case 121: case 125: case 128: case 132: need = 2; break;
      case 118: case 130: case 131: case 133: need = 4; break;
      case 113: case 134: need = 6; break;
      case 135: need = 3; break;
      case 136: need = 9; break;
      default: need = 0;
    }
    if (need == 0 || i + need > n) break;
    switch (type) {
      case 0: case 1: snprintf(line, sizeof(line), "%u Digital %u", channel, d[i]); break;
      case 2: case 3: snprintf(line, sizeof(line), "%u Analog %.2f", channel, s16(i) / 100.0); break;
      case 101: snprintf(line, sizeof(line), "%u Light %u lux", channel, u16(i)); break;
      case 102: snprintf(line, sizeof(line), "%u Presence %u", channel, d[i]); break;
      case 103: snprintf(line, sizeof(line), "%u Temperature %.1f \u00B0C", channel, s16(i) / 10.0); break;
      case 104: snprintf(line, sizeof(line), "%u Humidity %.1f %%", channel, d[i] / 2.0); break;
      case 113: snprintf(line, sizeof(line), "%u Acceleration %.2f %.2f %.2f g", channel, s16(i) / 1000.0, s16(i + 2) / 1000.0, s16(i + 4) / 1000.0); break;
      case 115: snprintf(line, sizeof(line), "%u Pressure %.1f hPa", channel, u16(i) / 10.0); break;
      case 116: snprintf(line, sizeof(line), "%u Voltage %.2f V", channel, u16(i) / 100.0); break;
      case 117: snprintf(line, sizeof(line), "%u Current %.3f A", channel, u16(i) / 1000.0); break;
      case 118: snprintf(line, sizeof(line), "%u Frequency %u Hz", channel, u32(i)); break;
      case 120: snprintf(line, sizeof(line), "%u Percentage %u %%", channel, d[i]); break;
      case 121: snprintf(line, sizeof(line), "%u Altitude %d m", channel, s16(i)); break;
      case 125: snprintf(line, sizeof(line), "%u Concentration %u ppm", channel, u16(i)); break;
      case 128: snprintf(line, sizeof(line), "%u Power %u W", channel, u16(i)); break;
      case 130: snprintf(line, sizeof(line), "%u Distance %.3f m", channel, u32(i) / 1000.0); break;
      case 131: snprintf(line, sizeof(line), "%u Energy %.3f kWh", channel, u32(i) / 1000.0); break;
      case 132: snprintf(line, sizeof(line), "%u Direction %u deg", channel, u16(i)); break;
      case 133: snprintf(line, sizeof(line), "%u Time %u", channel, u32(i)); break;
      case 134: snprintf(line, sizeof(line), "%u Gyro %.2f %.2f %.2f", channel, s16(i) / 100.0, s16(i + 2) / 100.0, s16(i + 4) / 100.0); break;
      case 135: snprintf(line, sizeof(line), "%u Colour %02X%02X%02X", channel, d[i], d[i + 1], d[i + 2]); break;
      case 136: snprintf(line, sizeof(line), "%u Position %.5f %.5f %.2f m", channel, s24(i) / 10000.0, s24(i + 3) / 10000.0, s24(i + 6) / 100.0); break;
      case 142: snprintf(line, sizeof(line), "%u Switch %u", channel, d[i]); break;
      default: line[0] = 0;
    }
    out += line;
    out += "\n";
    i += need;
  }
  return out;
}

void VirtualNode::publishRequestResult(const std::string& kind, const std::string& body) {
  const auto name = path(("repeater-" + _repeaterKey + "-" + kind + ".txt").c_str());
  const auto temporary = name + ".new";
  if (FILE* file = fopen(temporary.c_str(), "wb")) {
    fwrite(body.data(), 1, body.size(), file);
    if (fclose(file) == 0) portable::replaceFile(temporary.c_str(), name.c_str());
  }
}

void VirtualNode::repeaterData(const std::string& key, const std::string& kind) {
  uint8_t bytes[PUB_KEY_SIZE];
  if (key.size() != 2 * PUB_KEY_SIZE || !mesh::Utils::fromHex(bytes, PUB_KEY_SIZE, key.c_str())) return;
  if ((kind != "status" && kind != "telemetry" && kind != "acl") || key != _repeaterKey || (!_repeaterAdmin && !_repeaterGuest) ||
      static_cast<long>(millis() - _repeaterDeadline) >= 0) {
    _repeaterKey = key;
    publishRequestResult(kind, "ERROR Log in first.\n");
    return;
  }
  if (kind == "acl" && !_repeaterAdmin) { publishRequestResult(kind, "ERROR The access list needs the administrator password.\n"); return; }
  const ContactInfo* contact = lookupContactByPubKey(bytes, PUB_KEY_SIZE);
  if (!contact) { publishRequestResult(kind, "ERROR Node unknown.\n"); return; }
  uint8_t request[5] = {0};
  uint8_t length = 1;
  if (kind == "status") request[0] = 0x01;
  else if (kind == "telemetry") { request[0] = 0x03; length = 5; }   // the next bytes: all permissions
  else { request[0] = 0x05; length = 3; }
  uint32_t timeout = 0;
  remove(path(("repeater-" + key + "-" + kind + ".txt").c_str()).c_str());   // an empty answer means: not yet
  if (sendRequest(*contact, request, length, _requestTag, timeout) == MSG_SEND_FAILED) {
    publishRequestResult(kind, "ERROR Could not send the request.\n");
    return;
  }
  _requestKind = kind;
  _requestPending = true;
  _requestDeadline = millis() + timeout + 4000;
}

void VirtualNode::onContactResponse(const ContactInfo& contact, const uint8_t* data, uint8_t len) {
  if (_requestPending && !_repeaterPending && contactKey(contact) == _repeaterKey && len >= 4 && memcmp(data, &_requestTag, 4) == 0) {
    _requestPending = false;
    const uint8_t* body = data + 4;
    const size_t size = len - 4;
    std::string out;
    char line[96];
    if (_requestKind == "status") {
      struct Stats {
        uint16_t batt_milli_volts, curr_tx_queue_len;
        int16_t noise_floor, last_rssi;
        uint32_t n_packets_recv, n_packets_sent, total_air_time_secs, total_up_time_secs;
        uint32_t n_sent_flood, n_sent_direct, n_recv_flood, n_recv_direct;
        uint16_t err_events;
        int16_t last_snr;
        uint16_t n_direct_dups, n_flood_dups;
        uint32_t total_rx_air_time_secs, n_recv_errors;
      } s = {};
      memcpy(&s, body, std::min(size, sizeof(s)));
      snprintf(line, sizeof(line), "battery_mv %u\nqueue %u\nnoise_floor %d\nlast_rssi %d\nlast_snr %.2f\n", s.batt_milli_volts, s.curr_tx_queue_len, s.noise_floor, s.last_rssi, s.last_snr / 4.0);
      out += line;
      snprintf(line, sizeof(line), "recv %u\nsent %u\ntx_airtime %u\nrx_airtime %u\nuptime %u\n", s.n_packets_recv, s.n_packets_sent, s.total_air_time_secs, s.total_rx_air_time_secs, s.total_up_time_secs);
      out += line;
      snprintf(line, sizeof(line), "sent_flood %u\nsent_direct %u\nrecv_flood %u\nrecv_direct %u\n", s.n_sent_flood, s.n_sent_direct, s.n_recv_flood, s.n_recv_direct);
      out += line;
      snprintf(line, sizeof(line), "dups_flood %u\ndups_direct %u\nerrors %u\nrecv_errors %u\n", s.n_flood_dups, s.n_direct_dups, s.err_events, s.n_recv_errors);
      out += line;
    } else if (_requestKind == "telemetry") {
      out = lppText(body, size);
      if (out.empty()) out = "EMPTY\n";
    } else {
      for (size_t i = 0; i + 7 <= size; i += 7) {
        char hex[13];
        mesh::Utils::toHex(hex, &body[i], 6);
        snprintf(line, sizeof(line), "%s %u\n", hex, body[i + 6]);
        out += line;
      }
      if (out.empty()) out = "EMPTY\n";
    }
    publishRequestResult(_requestKind, out);
    return;
  }
  if (!_repeaterPending || contactKey(contact) != _repeaterKey) return;
  _repeaterPending = false;
  const bool accepted = len >= 7 && data[4] == 0;
  _repeaterAdmin = accepted && (data[6] & 1) != 0;
  _repeaterGuest = accepted && !_repeaterAdmin;
  _repeaterDeadline = millis() + 600000;
  publishRepeater(_repeaterKey, _repeaterAdmin ? "Administrator login accepted." : _repeaterGuest ? "Guest login accepted. Status and sensor readings are available; settings need the administrator password." : "Login was not accepted.");
}

void VirtualNode::onCommandDataRecv(const ContactInfo& contact, mesh::Packet*, uint32_t, const char* text) {
  if (_repeaterAdmin && contactKey(contact) == _repeaterKey) publishRepeater(_repeaterKey, text);
}

uint32_t VirtualNode::calcFloodTimeoutMillisFor(uint32_t pkt_airtime_millis) const {
  return SEND_TIMEOUT_BASE_MILLIS + (FLOOD_SEND_TIMEOUT_FACTOR * pkt_airtime_millis);
}

uint32_t VirtualNode::calcDirectTimeoutMillisFor(uint32_t pkt_airtime_millis, uint8_t path_len) const {
  uint8_t path_hash_count = path_len & 63;
  return SEND_TIMEOUT_BASE_MILLIS +
         ((pkt_airtime_millis * DIRECT_SEND_PERHOP_FACTOR + DIRECT_SEND_PERHOP_EXTRA_MILLIS) * (path_hash_count + 1));
}

void VirtualNode::onSendTimeout() {
  // simple_secure_chat's processAck() returns NULL (TODO upstream), so the base class
  // still fires the timeout after a successful ACK. Only report a real miss.
  if (expected_ack_crc == 0) return;
  expected_ack_crc = 0;
  printf("%s [%s] ERROR: timed out, no ACK.\n", ts().c_str(), tag());
}

// ------------------------------------------------------------ UI

void VirtualNode::showWelcome() {
  printf("[%s] node ready, public key: ", tag());
  mesh::Utils::printHex(Serial, self_id.pub_key, PUB_KEY_SIZE);
  printf("\n");
}

void VirtualNode::sendSelfAdvert(bool flood) {
  auto pkt = (_prefs.node_lat != 0 || _prefs.node_lon != 0)
                 ? createSelfAdvert(_prefs.node_name, _prefs.node_lat, _prefs.node_lon)
                 : createSelfAdvert(_prefs.node_name);
  if (!pkt) { printf("[%s] ERR: unable to create advert\n", tag()); return; }
  if (flood) floodOut(pkt); else sendZeroHop(pkt);
  printf("[%s] advert sent (%s)\n", tag(), flood ? "flood" : "zero hop");
}

void VirtualNode::onContactVisit(const ContactInfo& contact) {
  if (contact.type == ADV_TYPE_NONE || !contact.name[0]) return;  // skip reserved anon slots
  char tmp[40];
  int32_t secs = contact.last_advert_timestamp - getRTCClock()->getCurrentTime();
  AdvertTimeHelper::formatRelativeTimeDiff(tmp, secs, false);
  printf("   %-24s %-8s %s\n", contact.name, typeName(contact.type), tmp);
}

void VirtualNode::importCard(const char* command) {
  while (*command == ' ') command++;
  if (memcmp(command, "meshcore://", 11) == 0) {
    command += 11;
    int len = (int)strlen(command);
    while (len > 0 && !mesh::Utils::isHexChar(command[len - 1])) len--;
    if (len % 2 == 0 && len / 2 <= (int)sizeof(tmp_buf) && mesh::Utils::fromHex(tmp_buf, len / 2, command)) {
      if (importContact(tmp_buf, len / 2)) { printf("   imported.\n"); saveContacts(); return; }
    }
  }
  printf("   error: invalid format\n");
}

void VirtualNode::handleCommand(const char* command) {
  while (*command == ' ') command++;

  if (memcmp(command, "send ", 5) == 0) {
    if (!curr_recipient) { printf("   ERROR: no recipient selected (use 'to' cmd).\n"); return; }
    uint32_t est_timeout;
    int result = sendMessage(*curr_recipient, getRTCClock()->getCurrentTime(), 0, &command[5], expected_ack_crc, est_timeout);
    if (result == MSG_SEND_FAILED) {
      printf("   ERROR: unable to send.\n");
    } else {
      last_msg_sent = _ms->getMillis();
      printf("   (message sent - %s, timeout %u ms)\n", result == MSG_SEND_SENT_FLOOD ? "FLOOD" : "DIRECT", est_timeout);
    }
  } else if (memcmp(command, "public ", 7) == 0) {
    puts(sendPublic(&command[7]) ? "   Sent." : "   ERROR: unable to send");
  } else if (memcmp(command, "list", 4) == 0) {
    int n = command[4] == ' ' ? atoi(&command[5]) : 0;
    printf("   %d contacts:\n", getNumContacts());
    scanRecentContacts(n, this);
  } else if (memcmp(command, "to ", 3) == 0) {
    curr_recipient = searchContactsByPrefix(&command[3]);
    if (curr_recipient) printf("   Recipient %s now selected.\n", curr_recipient->name);
    else printf("   Error: Name prefix not found.\n");
  } else if (strcmp(command, "to") == 0) {
    if (curr_recipient) printf("   Current: %s\n", curr_recipient->name);
    else printf("   Err: no recipient selected\n");
  } else if (strcmp(command, "advert") == 0) {
    sendSelfAdvert(false);
  } else if (strcmp(command, "advert flood") == 0) {
    sendSelfAdvert(true);
  } else if (strcmp(command, "reset path") == 0) {
    if (curr_recipient) { resetPathTo(*curr_recipient); saveContacts(); printf("   Done.\n"); }
  } else if (strcmp(command, "card") == 0) {
    auto pkt = createSelfAdvert(_prefs.node_name, _prefs.node_lat, _prefs.node_lon);
    if (pkt) {
      uint8_t len = pkt->writeTo(tmp_buf);
      releasePacket(pkt);
      mesh::Utils::toHex(hex_buf, tmp_buf, len);
      printf("meshcore://%s\n", hex_buf);
    }
  } else if (memcmp(command, "import ", 7) == 0) {
    importCard(&command[7]);
  } else if (memcmp(command, "set ", 4) == 0) {
    const char* config = &command[4];
    if (memcmp(config, "af ", 3) == 0) _prefs.airtime_factor = (float)atof(&config[3]);
    else if (memcmp(config, "name ", 5) == 0) StrHelper::strncpy(_prefs.node_name, &config[5], sizeof(_prefs.node_name));
    else if (memcmp(config, "lat ", 4) == 0) _prefs.node_lat = atof(&config[4]);
    else if (memcmp(config, "lon ", 4) == 0) _prefs.node_lon = atof(&config[4]);
    else { printf("  ERROR: unknown config: %s\n", config); return; }
    savePrefs();
    printf("  OK\n");
  } else if (strcmp(command, "scan") == 0 || memcmp(command, "scan ", 5) == 0) {
    int secs = command[4] == ' ' ? atoi(&command[5]) : 0;
    startScan(secs > 0 ? secs : 10, 0xFF);   // all node types (only repeaters answer in current firmware)
  } else if (strcmp(command, "heard") == 0) {
    printHeard();
  } else if (strcmp(command, "whoami") == 0) {
    showWelcome();
  } else {
    printf("   ERROR: unknown command: %s (try 'help')\n", command);
  }
}

// ------------------------------------------------------------ scan / heard
// Uses the official zero-hop node discovery (same packets as companion_radio's
// discovery screen and simple_repeater's responder):
//   REQ : CONTROL  [0x80|prefix_only] [filter] [tag:4] ([since:4])
//   RESP: CONTROL  [0x90|node_type] [snr_x4 as heard by responder] [tag:4] [pubkey:8|32]
#define CTL_TYPE_NODE_DISCOVER_REQ   0x80
#define CTL_TYPE_NODE_DISCOVER_RESP  0x90

std::string VirtualNode::nameFor(const uint8_t* pub_key) {
  for (auto& h : _heard) if (memcmp(h.pub_key, pub_key, PUB_KEY_SIZE) == 0 && h.name[0]) return h.name;
  ContactInfo* c = lookupContactByPubKey(pub_key, PUB_KEY_SIZE);
  return c ? c->name : "";
}

void VirtualNode::onAdvertRecv(mesh::Packet* packet, const mesh::Identity& id, uint32_t timestamp, const uint8_t* app_data, size_t app_data_len) {
  AdvertDataParser parser(app_data, (uint8_t)app_data_len);
  if (parser.isValid() && !id.matches(self_id)) {
    Heard* h = nullptr;
    for (auto& x : _heard) if (memcmp(x.pub_key, id.pub_key, PUB_KEY_SIZE) == 0) { h = &x; break; }
    if (!h) { _heard.push_back({}); h = &_heard.back(); memcpy(h->pub_key, id.pub_key, PUB_KEY_SIZE); }
    StrHelper::strncpy(h->name, parser.hasName() ? parser.getName() : "", sizeof(h->name));
    h->type = parser.getType();
    h->hops = packet->getPathHashCount();
    h->snr = packet->getSNR();
    h->rssi = _vradio.getLastRSSI();
    h->last_seen = getRTCClock()->getCurrentTime();
    h->count++;
    _heardChanged = true;
  }
  BaseChatMesh::onAdvertRecv(packet, id, timestamp, app_data, app_data_len);  // keep normal contact handling
}

void VirtualNode::onControlDataRecv(mesh::Packet* packet) {
  uint8_t type = packet->payload[0] & 0xF0;
  if (type != CTL_TYPE_NODE_DISCOVER_RESP || packet->payload_len < 6 + 8) return;
  if (_scan_tag == 0 || (long)(millis() - _scan_until) > 0) return;
  if (memcmp(&packet->payload[2], &_scan_tag, 4) != 0) return;

  ScanResult r = {};
  int klen = std::min<int>(packet->payload_len - 6, PUB_KEY_SIZE);
  memcpy(r.pub_key, &packet->payload[6], klen);
  if (memcmp(r.pub_key, self_id.pub_key, PUB_KEY_SIZE) == 0) return;
  for (auto& s : _scan) if (memcmp(s.pub_key, r.pub_key, 8) == 0) return;  // duplicate
  r.type = packet->payload[0] & 0x0F;
  r.snr_out = ((int8_t)packet->payload[1]) / 4.0f;
  r.snr_in = packet->getSNR();
  r.rssi = _vradio.getLastRSSI();
  _scan.push_back(r);
  {
    Heard* h = nullptr;
    for (auto& x : _heard) if (memcmp(x.pub_key, r.pub_key, PUB_KEY_SIZE) == 0) { h = &x; break; }
    if (!h) { _heard.push_back({}); h = &_heard.back(); memcpy(h->pub_key, r.pub_key, PUB_KEY_SIZE); }
    h->type = r.type;
    h->hops = 0;
    h->snr = r.snr_in;
    h->rssi = r.rssi;
    h->last_seen = getRTCClock()->getCurrentTime();
    h->count++;
    _heardChanged = true;
    _scanDirty = true;
  }
  std::string n = nameFor(r.pub_key);
  printf("%s [%s] SCAN: %-8s %02X%02X%02X%02X  %-20s  snr ud %+.1f / ind %+.1f dB, rssi %.0f\n", ts().c_str(), tag(),
         typeName(r.type), r.pub_key[0], r.pub_key[1], r.pub_key[2], r.pub_key[3], n.c_str(), r.snr_out, r.snr_in, r.rssi);
}

void VirtualNode::startScan(int secs, uint8_t filter) {
  uint8_t data[6];
  data[0] = CTL_TYPE_NODE_DISCOVER_REQ;   // prefix_only = 0 -> responders send full public key
  data[1] = filter;                        // bitmask of (1 << ADV_TYPE_xxx)
  do { getRNG()->random((uint8_t*)&_scan_tag, 4); } while (_scan_tag == 0);
  memcpy(&data[2], &_scan_tag, 4);
  _scan.clear();
  auto pkt = createControlData(data, sizeof(data));
  if (!pkt) { _scan_tag = 0; printf("   ERROR: unable to create discover request\n"); return; }
  sendZeroHop(pkt);
  _scan_until = millis() + secs * 1000UL;
  printf("[%s] scanning %d s for nearby nodes (zero hop discover)...\n", tag(), secs);
}

void VirtualNode::renameTo(const char* name) {
  if (strncmp(_prefs.node_name, name, sizeof(_prefs.node_name)) == 0) return;
  StrHelper::strncpy(_prefs.node_name, name, sizeof(_prefs.node_name));
  savePrefs();
  sendSelfAdvert(false);   // tell the neighbours the new name
}

void VirtualNode::startServiceScan() {
  if (_scan_tag) return;
  startScan(10, 0xFF);
  _serviceScan = _scan_tag != 0;
  if (_serviceScan) publishScanState(true);
}

// scan.txt: "<1 while scanning, else 0> <nodes answered so far>", for the dashboard's progress line.
void VirtualNode::publishScanState(bool active) {
  const auto temporary = path("scan.new");
  FILE* output = fopen(temporary.c_str(), "wb");
  if (!output) return;
  fprintf(output, "%d %zu\n", active ? 1 : 0, _scan.size());
  if (fclose(output) == 0) portable::replaceFile(temporary.c_str(), path("scan.txt").c_str());
  _scanDirty = false;
  _scanPublishedAt = millis();
}

void VirtualNode::publishScan() {
  const auto temporary = path("scan-results.new");
  FILE* output = fopen(temporary.c_str(), "wb");
  if (!output) return;
  size_t count = 0;
  for (const auto& result : _scan) {
    if (count++ == 100) break;
    char hex[2 * PUB_KEY_SIZE + 1];
    mesh::Utils::toHex(hex, result.pub_key, PUB_KEY_SIZE);
    fprintf(output, "%s %s | SNR %.1f / %.1f dB | RSSI %.0f dBm\n",
            typeName(result.type), hex, result.snr_out, result.snr_in, result.rssi);
  }
  if (fclose(output) == 0 && portable::replaceFile(temporary.c_str(), path("scan-results.txt").c_str())) {
    remove(path("scan").c_str());
  }
}

void VirtualNode::printScan() {
  printf("[%s] scan done: %zu node(s) answered\n", tag(), _scan.size());
  for (auto& r : _scan) {
    char hex[2 * PUB_KEY_SIZE + 1]; mesh::Utils::toHex(hex, r.pub_key, 8);
    printf("   %-8s %s  %-20s  snr ud %+5.1f  ind %+5.1f  rssi %4.0f\n", typeName(r.type), hex,
           nameFor(r.pub_key).c_str(), r.snr_out, r.snr_in, r.rssi);
  }
}

void VirtualNode::printHeard() {
  std::vector<Heard> v = _heard;
  std::sort(v.begin(), v.end(), [](const Heard& a, const Heard& b) {
    return a.hops != b.hops ? a.hops < b.hops : a.snr > b.snr; });
  uint32_t now = getRTCClock()->getCurrentTime();
  printf("[%s] %zu node(s) heard via adverts (hops 0 = direct radio range):\n", tag(), v.size());
  printf("   %-8s %-8s %-24s %4s %6s %5s %5s %s\n", "type", "id", "name", "hops", "snr", "rssi", "n", "last");
  for (auto& h : v) {
    char hex[17]; mesh::Utils::toHex(hex, h.pub_key, 4);
    printf("   %-8s %-8s %-24s %4d %+6.1f %5.0f %5u %us ago\n", typeName(h.type), hex, h.name, h.hops,
           h.snr, h.rssi, h.count, now - h.last_seen);
  }
}

// Publishes the nodes this node has heard and the names it knows, for the backbone server:
//   heard.txt: <pubkey hex> <type> <hops> <snr> <rssi> <last seen unix time> <times heard> <name hex>
//   names.txt: <pubkey hex> <name hex>      (heard nodes and contacts)
// The names are hex so that any character is safe. Written at most every 10 seconds, only after a change.
static void hexOf(char* out, const char* text) {
  static const char digits[] = "0123456789abcdef";
  size_t n = 0;
  for (const unsigned char* p = (const unsigned char*)text; *p; ++p) { out[n++] = digits[*p >> 4]; out[n++] = digits[*p & 15]; }
  out[n] = 0;
}

void VirtualNode::publishNodes() {
  const auto write = [&](const char* name, const std::string& body) {
    const std::string target = path(name), temporary = target + ".new";
    if (FILE* file = fopen(temporary.c_str(), "wb")) {
      const bool ok = fwrite(body.data(), 1, body.size(), file) == body.size();
      if (fclose(file) == 0 && ok) portable::replaceFile(temporary.c_str(), target.c_str());
    }
  };
  std::string heard, names;
  char key[2 * PUB_KEY_SIZE + 1], name[2 * 32 + 1], line[256];
  for (const auto& h : _heard) {
    mesh::Utils::toHex(key, h.pub_key, PUB_KEY_SIZE);
    hexOf(name, h.name);
    snprintf(line, sizeof(line), "%s %u %u %.1f %.0f %u %u %s\n", key, h.type, h.hops, h.snr, h.rssi, h.last_seen, h.count, name);
    heard += line;
    snprintf(line, sizeof(line), "%s %s\n", key, name);
    if (h.name[0]) names += line;
  }
  ContactInfo contact;
  for (int i = 0; i < getNumContacts(); ++i) {
    if (!getContactByIdx(i, contact) || !contact.name[0]) continue;
    mesh::Utils::toHex(key, contact.id.pub_key, PUB_KEY_SIZE);
    hexOf(name, contact.name);
    snprintf(line, sizeof(line), "%s %s\n", key, name);
    names += line;
  }
  write("heard.txt", heard);
  write("names.txt", names);
}

void VirtualNode::loop() {
  BaseChatMesh::loop();
  // While a scan runs the list is published every second, so answers show up as they arrive.
  const unsigned long every = _serviceScan ? 1000 : 10000;
  if (_service && _serviceScan && _scanDirty && millis() - _scanPublishedAt >= 1000) publishScanState(true);
  if (_service && _sentDirty && millis() - _sentPublishedAt >= 1000) publishSent();
  if (_service && _heardChanged && (_nodesPublishedAt == 0 || millis() - _nodesPublishedAt >= every)) {
    _heardChanged = false;
    _nodesPublishedAt = millis();
    publishNodes();
  }
  if ((_repeaterPending || _repeaterAdmin) && static_cast<long>(millis() - _repeaterDeadline) >= 0) {
    publishRepeater(_repeaterKey, _repeaterPending ? "No answer from the repeater. It was reached by radio, but a repeater stays silent when the password is wrong: check the admin password and try again." : "Administrator session expired.");
    _repeaterPending = false;
    _repeaterAdmin = false;
  }
  if (_requestPending && static_cast<long>(millis() - _requestDeadline) >= 0) {
    _requestPending = false;
    publishRequestResult(_requestKind, "ERROR No answer from the node.\n");
  }
  if (_scan_tag && (long)(millis() - _scan_until) > 0) {
    printScan();
    if (_serviceScan) { publishScan(); publishScanState(false); publishNodes(); }
    _serviceScan = false;
    _scan_tag = 0;
  }
}
