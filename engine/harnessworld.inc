// Project Harness, 2026-12-31. GPL-3.0-only.
// Included once at global scope in worldimp.cpp. All changes run on the game thread.
#include <algorithm>
#include <chrono>
#include <cmath>
#include <filesystem>
#include <fstream>
#include <iomanip>
#include <locale>
#include <map>
#include <optional>
#include <sstream>
#include <utility>
#include <components/esm3/loadmisc.hpp>
#include <components/esm3/loadweap.hpp>
#include "../mwmechanics/damagesourcetype.hpp"
#include "../mwphysics/raycasting.hpp"
#include "../mwworld/class.hpp"
#include "../mwworld/actionequip.hpp"
#include "../mwworld/actiontake.hpp"
#include "../mwworld/worldmodel.hpp"
#include "../mwgui/mode.hpp"

namespace MWGui::HarnessWorld
{
    namespace
    {
        using MWWorld::Ptr;
        using Vec = osg::Vec3f;
        using Clock = std::chrono::steady_clock;
        constexpr float Range = 1050.f;
        constexpr float Gravity = Constants::GravityConst * Constants::UnitsPerMeter;

        auto world() { return MWBase::Environment::get().getWorld(); }
        auto mechanics() { return MWBase::Environment::get().getMechanicsManager(); }
        Vec pos(const Ptr& p) { return p.getRefData().getPosition().asVec3(); }
        std::string cell(const Ptr& p) { return p.getCell()->getCell()->getId().serializeText(); }
        std::string record(const Ptr& p) { return p.getCellRef().getRefId().serializeText(); }
        std::string uid(const Ptr& p)
        {
            const auto num = p.getCellRef().getRefNum();
            return std::to_string(num.mIndex) + "-" + std::to_string(num.mContentFile);
        }
        bool active(const Ptr& p)
        {
            return !p.isEmpty() && p.isInCell() && p.getCellRef().getCount(false) > 0
                && p.getRefData().isEnabled() && p.getRefData().getBaseNode()
                && !p.getRefData().isDeletedByContentFile() && p.getCellRef().getRefNum().isSet();
        }
        bool awake(const Ptr& actor)
        {
            if (!active(actor) || !actor.getClass().isNpc())
                return false;
            const auto& stats = actor.getClass().getCreatureStats(actor);
            return !stats.isDead() && !stats.getKnockedDown();
        }
        Vec eye(const Ptr& actor)
        {
            return pos(actor) + Vec(0, 0, world()->getHalfExtents(actor).z() * 1.7f);
        }
        bool clearPath(const Vec& from, const Vec& to, const Ptr& ignore, const Ptr& endpoint)
        {
            const auto hit = world()->getRayCasting()->castRay(from, to, { ignore, endpoint });
            return !hit.mHit;
        }
        bool inView(const Ptr& observer, const Vec& point)
        {
            const auto angle = observer.getRefData().getPosition().rot[2];
            return Vec(std::sin(angle), std::cos(angle), 0.f) * (point - pos(observer)) >= 0.f;
        }

        std::string quote(std::string_view text)
        {
            std::string result = "\"";
            for (unsigned char ch : text)
            {
                if (ch == '"' || ch == '\\')
                    result += '\\';
                result += ch >= 32 ? static_cast<char>(ch) : ' ';
            }
            return result + '"';
        }
        std::ostringstream json()
        {
            std::ostringstream os;
            os.imbue(std::locale::classic());
            os << std::setprecision(9) << std::boolalpha;
            return os;
        }
        std::string coords(const Vec& p)
        {
            auto out = json();
            out << '[' << p.x() << ',' << p.y() << ',' << p.z() << ']';
            return out.str();
        }

        struct Item
        {
            bool allowed = false, take = false, toss = false, strike = false;
            float weight = 0;
            std::string state;
        };

        // Reject containers, activators, hidden items, stacks, and any source whose
        // normal scripted activation cannot safely be reproduced here.
        Item inspect(const Ptr& p, const Ptr& player, const Ptr& target)
        {
            Item info;
            if (!active(p) || p.getCell() != player.getCell() || p.getCellRef().getCount(false) != 1
                || (pos(p) - eye(player)).length() > 180.f || (pos(p) - pos(player)).length() > 180.f)
                return info;
            const auto& cls = p.getClass();
            if (!cls.isItem(p) || cls.isGold(p) || !cls.showsInInventory(p) || !cls.hasToolTip(p)
                || cls.getName(p).empty() || !clearPath(eye(player), pos(p) + Vec(0,0,3), player, p))
                return info;
            const auto& ref = p.getCellRef();
            Ptr victim;
            info.allowed = mechanics()->isAllowedToUse(player, p, victim);
            info.weight = cls.getWeight(p);
            if (!std::isfinite(info.weight) || info.weight < 0.f)
                return {};
            info.take = cls.getScript(p).empty() && !p.getRefData().getLuaScripts()
                && MWBase::Environment::get().getWindowManager()->isAllowed(GW_Inventory)
                && !player.getClass().getNpcStats(player).isWerewolf();
            info.toss = info.take && p.getType() == ESM::Miscellaneous::sRecordId && !cls.isKey(p)
                && !cls.isSoulGem(p) && info.weight > 0.f && info.weight <= 5.f;
            if (info.take && p.getType() == ESM::Weapon::sRecordId && (pos(target) - pos(player)).length() <= 200.f)
            {
                const auto type = p.get<ESM::Weapon>()->mBase->mData.mType;
                if ((type == ESM::Weapon::AxeOneHand || type == ESM::Weapon::AxeTwoHand)
                    && cls.canBeEquipped(p, player).first != 0 && cls.getEnchantment(p).empty()
                    && player.getClass().getContainerStore(player).count(ref.getRefId()) == 0)
                {
                    const float reach = MWMechanics::getMeleeWeaponReach(player, p);
                    info.strike = MWMechanics::isInMeleeReach(player, target, reach)
                        && MWMechanics::getHitContact(player, reach).first == target;
                }
            }
            auto out = json();
            const auto owner = ref.getOwner().empty() ? ref.getFaction() : ref.getOwner();
            out << R"({"uid":)" << quote(uid(p)) << R"(,"recordId":)" << quote(record(p))
                << R"(,"name":)" << quote(cls.getName(p)) << R"(,"position":)" << coords(pos(p))
                << R"(,"owner":)" << quote(owner.serializeText()) << R"(,"allowed":)" << info.allowed
                << R"(,"weight":)" << info.weight << R"(,"canTake":)" << info.take
                << R"(,"canThrow":)" << info.toss << R"(,"canStrike":)" << info.strike << '}';
            info.state = out.str();
            return info;
        }

        struct Snapshot
        {
            std::string id, location, actor;
            Clock::time_point expires;
            std::map<std::string, std::string> items;
        };
        struct Witness
        {
            std::string name;
            bool seen = false, heard = false, impact = false;
        };
        struct Operation
        {
            std::string id, location, actor, verb, item, name;
            ESM::RefNum ref;
            Vec position, velocity;
            float age = 0, weight = 0, before = 0, after = 0;
            bool theft = false, removed = false, same = false, dead = false;
            bool resting = false, falling = false, awaiting = false, hit = false;
            int delta = 0;
            std::map<std::string, Witness> witnesses;
        };
        Snapshot offered;
        std::optional<Operation> current;

        bool validPair(const Ptr& player, const Ptr& target)
        {
            return awake(player) && awake(target) && player != target && target.getCell() == player.getCell()
                && (pos(player) - pos(target)).length() <= Range && world()->getLOS(player, target)
                && !mechanics()->isAttackingOrSpell(player);
        }

        void publish(const Operation& op, std::string_view status, std::string_view reason = {})
        {
            auto out = json();
            out << R"({"version":"v1","id":)" << quote(op.id) << R"(,"verb":)" << quote(op.verb)
                << R"(,"uid":)" << quote(op.item) << R"(,"recordId":)" << quote(op.name)
                << R"(,"cell":)" << quote(op.location) << R"(,"status":)" << quote(status)
                << R"(,"reason":)" << quote(reason) << R"(,"position":)" << coords(op.position)
                << R"(,"theft":)" << op.theft << R"(,"removed":)" << op.removed
                << R"(,"sameInstance":)" << op.same << R"(,"inventoryDelta":)" << op.delta
                << R"(,"hitUid":)" << quote(op.hit ? op.actor : "") << R"(,"hpBefore":)" << op.before
                << R"(,"hpAfter":)" << op.after << R"(,"dead":)" << op.dead << R"(,"witnesses":[)";
            bool first = true;
            for (const auto& [key, w] : op.witnesses)
            {
                if (!w.seen && !w.heard && !w.impact)
                    continue;
                if (!first)
                    out << ',';
                first = false;
                out << R"({"uid":)" << quote(key) << R"(,"recordId":)" << quote(w.name)
                    << R"(,"seen":)" << w.seen << R"(,"heard":)" << w.heard
                    << R"(,"impactSeen":)" << (w.impact && op.hit && status == "hit") << '}';
            }
            out << "]}\n";
#ifdef HARNESS_WORLD_TEST
            Log(Debug::Info) << "[HARNESS_WORLD] " << out.str();
#endif
            std::ofstream file("Harness/world-result.tmp", std::ios::binary | std::ios::trunc);
            file << out.str();
            file.close();
            std::error_code ec;
            if (file)
                std::filesystem::rename("Harness/world-result.tmp", "Harness/world-result.txt", ec);
            if (!file || ec)
                Log(Debug::Warning) << "[HARNESS_WORLD] receipt write failed";
        }

        // Hearing alone never identifies either the thrower or the thief.
        void perceive(Operation& op, const Ptr& player, const Ptr& object, const Vec& point,
            bool pickup, bool impact, bool noise)
        {
            std::vector<Ptr> nearby;
            mechanics()->getActorsInRange(point, Range, nearby);
            for (const auto& actor : nearby)
            {
                if (actor == player || !awake(actor) || actor.getCell() != player.getCell())
                    continue;
                auto& w = op.witnesses[uid(actor)];
                w.name = record(actor);
                if (noise && (pos(actor) - point).length() <= 350.f
                    && !world()->getRayCasting()->castRay(eye(actor), point,
                        MWPhysics::CollisionType_World | MWPhysics::CollisionType_Door
                            | MWPhysics::CollisionType_HeightMap).mHit)
                    w.heard = true;
                if (!inView(actor, point) || !clearPath(eye(actor), point, actor, object))
                    continue;
                if (pickup && world()->getLOS(actor, player) && mechanics()->awarenessCheck(player, actor))
                    w.seen = true;
                if (impact)
                    w.impact = true;
            }
        }

        void finish(std::string_view error = {})
        {
            auto op = std::move(*current);
            current.reset();
            const auto status = !error.empty() ? "denied" : op.verb == "take" ? "taken"
                : op.verb == "move" ? "moved" : op.hit ? "hit" : "miss";
            publish(op, status, error);
        }
    }

    void clear()
    {
        offered = {};
        current.reset();
    }

    std::string snapshot(const std::string& id, const Ptr& target)
    {
        offered = {};
        const auto player = MWMechanics::getPlayer();
        if (current || !validPair(player, target))
            return {};
        Snapshot view;
        view.id = id;
        view.location = cell(player);
        view.actor = uid(target);
        auto out = json();
        out << R"({"version":"v1","id":)" << quote(id) << R"(,"cell":)" << quote(view.location)
            << R"(,"player":)" << coords(pos(player)) << R"(,"target":{"uid":)" << quote(view.actor)
            << R"(,"recordId":)" << quote(record(target)) << R"(,"position":)" << coords(pos(target))
            << R"(,"hp":)" << target.getClass().getCreatureStats(target).getHealth().getCurrent()
            << R"(},"items":[)";
        player.getCell()->forEach([&](const Ptr& p) {
            Item info;
            try { info = inspect(p, player, target); }
            catch (const std::exception&) { return true; }
            if (info.state.empty())
                return true;
            if (!view.items.empty())
                out << ',';
            out << info.state;
            view.items.emplace(uid(p), info.state);
            return view.items.size() < 24;
        });
        out << "]}";
        view.expires = Clock::now() + std::chrono::seconds(15);
        offered = std::move(view);
        return out.str();
    }

    // Only the engine's actual hit (after Lua combat handlers, armor and difficulty)
    // can confirm damage. No second application of damage or crime reporting.
    void applied(const Ptr& victim, const Ptr& attacker, const ESM::RefId& object,
        MWMechanics::DamageSourceType source, bool successful, float before, float after, bool dead)
    {
        if (!current || !current->awaiting || attacker != MWMechanics::getPlayer()
            || source != (current->verb == "strike" ? MWMechanics::DamageSourceType::Melee
                                                    : MWMechanics::DamageSourceType::Ranged)
            || current->actor != uid(victim) || current->name != object.serializeText())
            return;
        current->awaiting = false;
        current->hit = successful;
        if (successful)
        {
            current->before = before;
            current->after = after;
            current->dead = dead;
        }
    }

    namespace
    {
        void sound(const Vec& point, const ESM::RefId& id)
        {
            if (!id.empty())
                MWBase::Environment::get().getSoundManager()->playSound3D(point, id, 1.f, 1.f);
        }

        bool take(Operation& op, const Ptr& p, const Ptr& player, const Ptr& target, bool allowed)
        {
            auto& inventory = player.getClass().getInventoryStore(player);
            const auto recordId = p.getCellRef().getRefId();
            const auto pickup = p.getClass().getUpSoundId(p);
            const int count = inventory.count(recordId);
            perceive(op, player, p, pos(p) + Vec(0,0,3), true, false, !pickup.empty());
            MWWorld::ActionTake action(p);
            action.execute(player, true); // Includes itemTaken, add, deleteObject.
            op.removed = p.getCellRef().getCount() == 0;
            op.delta = inventory.count(recordId) - count;
            op.theft = !allowed && op.removed;
            if (!op.removed || op.delta != 1)
            {
                finish("transfer_unconfirmed");
                return false;
            }
            sound(op.position, pickup);
            if (op.verb == "take")
            {
                finish();
                return true;
            }

            const auto axe = action.getTarget();
            MWWorld::ActionEquip(axe).execute(player);
            auto equipped = inventory.getSlot(MWWorld::InventoryStore::Slot_CarriedRight);
            if (equipped == inventory.end() || *equipped != axe)
            {
                finish("equip_failed");
                return false;
            }
            Vec point;
            Ptr actual;
            const bool success = player.getClass().evaluateHit(player, actual, point);
            if (actual != target || !validPair(player, target))
            {
                finish("target_changed");
                return false;
            }
            op.resting = true;
            op.awaiting = true;
            if (success)
                perceive(op, player, actual, point, false, true, true);
            player.getClass().hit(player, 1.f, ESM::Weapon::AT_Chop, actual, point, success);
            return true;
        }

        // Retain the original reference. Never use placeObject, which copies it.
        bool relocate(Operation& op, const Ptr& item, const Vec& position)
        {
            const Ptr moved = world()->moveObject(item, position);
            op.position = pos(moved);
            op.same = active(moved) && moved.getCellRef().getRefNum() == op.ref
                && cell(moved) == op.location && (op.position - position).length2() < 0.01f;
            return op.same;
        }

        bool launch(Operation& op, const Ptr& item, const Ptr& player, const Ptr& target, bool allowed)
        {
            const bool toss = op.verb == "throw";
            Vec direction = pos(target) - pos(player);
            direction.z() = 0;
            if (direction.normalize() < 70.f || world()->isSwimming(player))
                return false;
            Vec hand = eye(player) + direction * 34.f - Vec(0,0,15);
            if (!clearPath(eye(player), hand, player, item)
                || !clearPath(pos(item) + Vec(0,0,3), hand, item, player))
                return false;
            const Vec goal = pos(target) + Vec(0,0,world()->getHalfExtents(target).z() * 1.25f);
            const float speed = 820.f / std::sqrt(1.f + 0.12f * op.weight);
            const float time = std::max(0.10f, (goal - hand).length() / speed);
            op.velocity = toss ? (goal - hand) / time + Vec(0,0,Gravity * time * 0.5f)
                               : direction * 35.f;
            perceive(op, player, item, pos(item) + Vec(0,0,3), true, false, false);
            if (player.getCell()->isExterior() && (std::floor(hand.x()/8192) != std::floor(pos(item).x()/8192)
                || std::floor(hand.y()/8192) != std::floor(pos(item).y()/8192)))
                return false;
            if (!relocate(op, item, hand))
                return false;
            if (!allowed)
            {
                // Register one theft, then apply the same ownership reset as
                // ContainerStore::add to the loose item now held by the player.
                mechanics()->itemTaken(player, item, Ptr(), 1);
                op.theft = true;
                item.getCellRef().setOwner(ESM::RefId());
                item.getCellRef().resetGlobalVariable();
                item.getCellRef().setFaction(ESM::RefId());
                item.getCellRef().setFactionRank(-2);
            }
            return true;
        }

        // Sweep short segments with the item and player excluded. Once a
        // solid is encountered the same item drops vertically, without
        // applying a second hit or passing through a wall to reach a target.
        void advance(Operation& op, const Ptr& player, float dt)
        {
            const Ptr item = MWBase::Environment::get().getWorldModel()->getPtr(op.ref);
            if (!active(item) || item.getCell() != player.getCell() || uid(item) != op.item
                || record(item) != op.name || item.getCellRef().getCount(false) != 1
                || (pos(item) - op.position).length2() > 0.01f)
            {
                op.same = false;
                return finish("item_changed");
            }
            Vec position = op.position;
            constexpr int solids = MWPhysics::CollisionType_World | MWPhysics::CollisionType_HeightMap
                | MWPhysics::CollisionType_Door;
            while (dt > 0.f && !op.resting)
            {
                const float step = std::min(dt, 1.f / 120.f);
                dt -= step;
                const Vec next = position + op.velocity * step - Vec(0,0,Gravity * step * step * 0.5f);
                op.velocity.z() -= Gravity * step;
                if (item.getCell()->isExterior() && (std::floor(next.x()/8192) != std::floor(position.x()/8192)
                    || std::floor(next.y()/8192) != std::floor(position.y()/8192)))
                {
                    op.falling = true;
                    op.velocity = Vec();
                    continue;
                }
                const auto hit = world()->getRayCasting()->castRay(position, next, { item, player }, {},
                    op.falling ? solids : MWPhysics::CollisionType_Default);
                if (!hit.mHit)
                {
                    position = next;
                    continue;
                }
                const Ptr& other = hit.mHitObject;
                const bool contact = !op.falling && op.verb == "throw" && awake(other)
                    && uid(other) == op.actor && other.getCell() == player.getCell();
                const auto noise = item.getClass().getDownSoundId(item);
                sound(hit.mHitPos, noise);
                perceive(op, player, other, hit.mHitPos, false, contact, !noise.empty());
                if (contact)
                {
                    // A small blunt impact. Never call projectileHit: it requires
                    // two Weapon records and can spawn ammunition in the victim.
                    const float speed = op.velocity.length() / Constants::UnitsPerMeter;
                    const float damage = std::clamp(op.weight * speed * speed * 0.01f, 0.1f, 5.f);
                    op.awaiting = true;
                    MWBase::Environment::get().getLuaManager()->onHit(player, other, Ptr(), item,
                        0, 1.f, damage, true, hit.mHitPos, true, MWMechanics::DamageSourceType::Ranged);
                }
                position = hit.mHitPos + hit.mHitNormal * 2.f;
                const bool actor = !other.isEmpty() && other.getClass().isActor();
                op.resting = !actor && hit.mHitNormal.z() > 0.35f;
                op.falling = true;
                op.velocity = Vec();
            }
            if (!relocate(op, item, position))
                finish("position_unconfirmed");
        }
    }

    void tick(float dt)
    {
        if (!current || dt <= 0.f)
            return;
        try
        {
            const Ptr player = MWMechanics::getPlayer();
            current->age += dt;
            if (!active(player) || cell(player) != current->location || current->age >= 4.f)
                return finish("interrupted");
            if (!current->resting)
                advance(*current, player, std::min(0.1f, dt));
            if (current && current->resting && !current->awaiting)
                finish();
        }
        catch (const std::exception&)
        {
            if (current)
                finish("physics_failed");
        }
    }

    bool execute(const std::string& id, const std::string& verb, const std::string& itemId, const Ptr& target)
    {
        if (current || id.empty() || offered.id != id)
            return false;
        Snapshot view = std::exchange(offered, Snapshot{});
        Operation op;
        op.id = id;
        op.verb = verb;
        op.item = itemId;
        op.actor = view.actor;
        op.location = view.location;
        const auto player = MWMechanics::getPlayer();
        const auto it = view.items.find(itemId);
        if (Clock::now() >= view.expires || it == view.items.end() || !validPair(player, target)
            || uid(target) != view.actor || cell(player) != view.location
            || MWBase::Environment::get().getWindowManager()->getMode() != GM_Dialogue)
        {
            publish(op, "denied", "expired");
            return false;
        }
        Ptr item;
        player.getCell()->forEach([&](const Ptr& p) {
            if (uid(p) != itemId)
                return true;
            item = p;
            return false;
        });
        if (item.isEmpty())
        {
            publish(op, "denied", "missing");
            return false;
        }
        op.position = pos(item);
        op.name = record(item);
        op.ref = item.getCellRef().getRefNum();
        const auto info = inspect(item, player, target);
        op.weight = info.weight;
        if (info.state != it->second || !info.take
            || !(verb == "take" || (verb == "strike" && info.strike)
                || ((verb == "move" || verb == "throw") && info.toss)))
        {
            publish(op, "denied", "unavailable");
            return false;
        }
        current = std::move(op);
        try
        {
            if (verb == "take" || verb == "strike")
                return take(*current, item, player, target, info.allowed);
            if (launch(*current, item, player, target, info.allowed))
                return true;
            finish("blocked");
        }
        catch (const std::exception&)
        {
            if (current)
                finish("execution_failed");
        }
        return false;
    }
}
