// Project Harness, 2026-12-31. GPL-3.0-only. Included inside namespace MWGui.
// Lua may run on another thread. Never use a mailbox file alone as authorization.
namespace
{
    std::mutex sBarterMutex;
    std::string sBarterTicket, sBarterActor;
    std::chrono::steady_clock::time_point sBarterDeadline;

    std::string takeBarterTicket(const MWWorld::Ptr& actor)
    {
        std::lock_guard guard(sBarterMutex);
        std::string ticket;
        ticket.swap(sBarterTicket);
        if (ticket.empty() || std::chrono::steady_clock::now() >= sBarterDeadline
            || actor.isEmpty() || actor.getCellRef().getRefNum().toString() != sBarterActor)
            return {};
        return ticket;
    }
}

void armBarterTicket(const std::string& actor, const std::string& ticket)
{
    if (ticket.empty() || ticket.size() > 40 || ticket.find_first_not_of("0123456789") != std::string::npos)
        return;
    std::lock_guard guard(sBarterMutex);
    sBarterActor = actor;
    sBarterTicket = ticket;
    sBarterDeadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(750);
}

namespace HarnessWorld
{
    std::string willingness(const MWWorld::Ptr& npc);
    bool accompany(const std::string& id, const std::string& reason, const MWWorld::Ptr& npc);
    std::string snapshot(const std::string& id, const MWWorld::Ptr& target);
    bool execute(const std::string& id, const std::string& verb, const std::string& uid, const MWWorld::Ptr& target);
}

namespace
{
    std::string hexText(std::string_view input)
    {
        constexpr char hex[] = "0123456789abcdef";
        std::string result;
        result.reserve(input.size() * 2);
        for (unsigned char c : input)
        {
            result += hex[c >> 4];
            result += hex[c & 15];
        }
        return result;
    }

    std::string plainText(const std::string& hex)
    {
        if (hex.size() % 2 || hex.size() > 4096)
            return {};
        std::string result;
        for (size_t i = 0; i < hex.size(); i += 2)
        {
            unsigned int value = 0;
            const auto* start = hex.data() + i;
            const auto parsed = std::from_chars(start, start + 2, value, 16);
            if (parsed.ec != std::errc{} || parsed.ptr != start + 2 || value < 32 || value == '#')
                return {};
            result += static_cast<char>(value);
        }
        return result;
    }
}

namespace
{
    // One writer, one reader. A completed rename is the only visible transition.
    void publishDialogueMarker(const std::string& path, const std::string& token)
    {
        const auto tmp = path + ".tmp";
        std::ofstream out(tmp, std::ios::binary | std::ios::trunc);
        out << token << '\n';
        out.close();
        std::error_code ec;
        if (out)
            std::filesystem::rename(tmp, path, ec);
        if (!out || ec)
            Log(Debug::Warning) << "Harness dialogue marker unavailable";
    }
}

void DialogueWindow::clear()
{
    resetReference();
    mSpokenTicket.clear();
    mSpokenProduct.clear();
    if (!mChat)
        return;
    mPending.clear();
    mFeedbackId.clear();
    resetProposal();
    mPreviews.clear();
    mVariants.clear();
    mDraft.clear();
    mQuery.clear();
    {
        std::lock_guard guard(sBarterMutex);
        sBarterTicket.clear();
    }
    publishDialogueMarker("Harness/reset.txt", std::to_string(Clock::now().time_since_epoch().count()));
}

void DialogueWindow::initChat()
{
    std::string mode;
    std::ifstream("Harness/mode.txt") >> mode;
    if (mode != "full" && mode != "rewrite")
        return;

    std::ifstream labels("Harness/ui.txt", std::ios::binary);
    for (auto& label : mLabels)
        if (!std::getline(labels, label) || label.empty())
            return;

    auto* parent = mGoodbyeButton->getParent();
    mMainWidget->castType<MyGUI::Window>()->setMinSize(MyGUI::IntSize(550, 345));
    auto* history = mHistory->getParent();
    history->setSize(history->getWidth(), history->getHeight() - 94);
    mScrollBar->setSize(mScrollBar->getWidth(), mScrollBar->getHeight() - 94);
    mTopicsList->setCoord(mTopicsList->getCoord() + MyGUI::IntCoord(0, 24, 0, -24));
    auto* title = parent->createWidget<MyGUI::TextBox>("HeaderText", MyGUI::IntCoord(398, 31, 166, 22),
        MyGUI::Align::Right | MyGUI::Align::Top);
    title->setCaption(mLabels[0]);
    const auto stretch = MyGUI::Align::HStretch | MyGUI::Align::Bottom;
    const auto right = MyGUI::Align::Right | MyGUI::Align::Bottom;
    mHint = parent->createWidget<MyGUI::EditBox>("MW_TextEditClient", MyGUI::IntCoord(16, 293, 364, 58), stretch);
    mHint->setEditReadOnly(true);
    mHint->setEditMultiLine(true);
    mHint->setEditWordWrap(true);
    mHint->setNeedMouseFocus(false);
    mChat = parent->createWidget<MyGUI::EditBox>("MW_TextEdit", MyGUI::IntCoord(15, 355, 191, 26), stretch);
    mChat->setMaxTextLength(480);
    mChat->eventEditTextChange += MyGUI::newDelegate(this, &DialogueWindow::edited);
    mChat->eventEditSelectAccept += MyGUI::newDelegate(this, &DialogueWindow::submit);
    auto* button = parent->createWidget<MyGUI::Button>("MW_Button", MyGUI::IntCoord(211, 355, 93, 26), right);
    button->setCaption(mLabels[1]);
    button->eventMouseButtonClick += MyGUI::newDelegate(this, &DialogueWindow::send);
    mStyle = parent->createWidget<MyGUI::Button>("MW_Button", MyGUI::IntCoord(309, 355, 71, 26), right);
    mStyle->eventMouseButtonClick += MyGUI::newDelegate(this, &DialogueWindow::toggleStyle);
    mApprove = parent->createWidget<MyGUI::Button>("MW_Button", MyGUI::IntCoord(15, 320, 138, 26),
        MyGUI::Align::Left | MyGUI::Align::Bottom);
    mReject = parent->createWidget<MyGUI::Button>("MW_Button", MyGUI::IntCoord(162, 320, 138, 26),
        MyGUI::Align::Left | MyGUI::Align::Bottom);
    mApprove->setCaption(mLabels[9]);
    mReject->setCaption(mLabels[11]);
    mApprove->eventMouseButtonClick += MyGUI::newDelegate(this, &DialogueWindow::approve);
    mReject->eventMouseButtonClick += MyGUI::newDelegate(this, &DialogueWindow::reject);
    resetProposal();
    mRewrite = mode == "rewrite";
    mStyle->setCaption(mRewrite ? mLabels[2] : mLabels[3]);
}

void DialogueWindow::resetProposal()
{
    mAccepted.clear();
    mProposal.clear();
    if (mApprove)
    {
        mApprove->setVisible(false);
        mReject->setVisible(false);
    }
}

void DialogueWindow::reject(MyGUI::Widget*)
{
    resetProposal();
    mPending.clear();
    mHint->setOnlyText(mLabels[10]);
}

void DialogueWindow::approve(MyGUI::Widget*)
{
    if (mProposal.empty() || mPending.empty() || mOptions != options() || Clock::now() - mSentAt > std::chrono::seconds(12))
        return reject(nullptr);
    std::ofstream out("Harness/approve.tmp", std::ios::binary | std::ios::trunc);
    out << mPending << '\n';
    out.close();
    std::error_code ec;
    if (out)
        std::filesystem::rename("Harness/approve.tmp", "Harness/approve.txt", ec);
    if (!out || ec)
        return reject(nullptr);
    mAccepted = std::move(mProposal);
    mProposal.clear();
    mApprove->setVisible(false);
    mReject->setVisible(false);
}

void DialogueWindow::pollFeedback()
{
    if (mFeedbackId.empty())
        return;
    const auto now = Clock::now();
    if (now < mFeedbackPoll)
        return;
    mFeedbackPoll = now + std::chrono::milliseconds(100);
    if (now - mFeedbackStart > std::chrono::seconds(15))
    {
        mFeedbackId.clear();
        return;
    }
    std::ifstream in("Harness/world-feedback.txt", std::ios::binary);
    std::string id, encoded;
    if (std::getline(in, id) && id == mFeedbackId && std::getline(in, encoded))
    {
        mFeedbackId.clear();
        const auto text = plainText(encoded);
        if (!text.empty())
            MWBase::Environment::get().getWindowManager()->messageBox(text);
    }
}

void DialogueWindow::toggleStyle(MyGUI::Widget*)
{
    mRewrite = !mRewrite;
    mStyle->setCaption(mRewrite ? mLabels[2] : mLabels[3]);
    for (const auto& [index, original, variant] : mVariants)
        mHistoryContents.at(index)->mText = mRewrite ? variant : original;
    updateHistory();
}

void DialogueWindow::edited(MyGUI::EditBox*)
{
    if (mWriting)
        return;
    mDraft.clear();
    if (mKind == "click")
    {
        mPending.clear();
        mHint->setOnlyText("");
    }
}

void DialogueWindow::insertDraft(const std::string& text)
{
    const std::string current = mChat->getOnlyText().asUTF8();
    if (text.empty() || (!current.empty() && current != mDraft))
    {
        mHint->setOnlyText(text);
        return;
    }
    mWriting = true;
    mDraft = text;
    mChat->setOnlyText(text);
    mChat->setTextCursor(mChat->getTextLength());
    mWriting = false;
    MWBase::Environment::get().getWindowManager()->setKeyFocusWidget(mChat);
}

void DialogueWindow::suggest(const std::string& label)
{
    if (label.empty() || mGoodbye)
        return;
    resetProposal();
    mPending.clear();
    mHint->setOnlyText("");
    mKind = "click";
    if (label == mLabels[7] || label == mLabels[8])
        return insertDraft(label);
    const auto cached = mPreviews.find(label);
    if (cached != mPreviews.end())
    {
        const auto text = cached->second;
        mPreviews.erase(cached);
        return insertDraft(text);
    }
    request("click", label);
}

void DialogueWindow::submit(MyGUI::EditBox*)
{
    send(nullptr);
}

void DialogueWindow::send(MyGUI::Widget*)
{
    const std::string question = mChat->getOnlyText().asUTF8();
    if (mGoodbye || question.find_first_not_of(" \t\r\n") == std::string::npos)
        return;
    mDraft.clear();
    request("ask", question);
    if (!mPending.empty())
    {
        addMessageBox("> " + question);
        mChat->setOnlyText("");
    }
    MWBase::Environment::get().getWindowManager()->setKeyFocusWidget(mChat);
}

std::vector<DialogueWindow::Option> DialogueWindow::options()
{
    std::vector<Option> result;
    if (mGoodbye)
        return result;
    const auto manager = MWBase::Environment::get().getDialogueManager();
    if (manager->isInChoice())
    {
        for (const auto& choice : manager->getChoices())
            result.emplace_back("choice", choice.first, choice.second);
        return result;
    }
    const auto& gmst = MWBase::Environment::get().getESMStore()->get<ESM::GameSetting>();
    static constexpr std::pair<const char*, const char*> services[] = {
        { "sTravel", "travel" }, { "sBarter", "barter" }, { "sSpells", "spells" },
        { "sServiceTrainingTitle", "training" }, { "sRepair", "repair" }, { "sEnchanting", "enchanting" },
        { "sPersuasion", "persuasion" }, { "sSpellMakingMenuTitle", "spellmaking" }, { "sCompanionShare", "companion" }
    };
    for (size_t i = 0; i < mTopicsList->getItemCount(); ++i)
    {
        const auto& label = mTopicsList->getItemNameAt(i);
        if (label.empty())
            continue;
        if (label == mLabels[7] || label == mLabels[8])
            continue;
        std::string kind = "topic";
        for (const auto& [key, service] : services)
            if (label == gmst.find(key)->mValue.getString())
                kind = service;
        result.emplace_back(kind, label, static_cast<int>(i));
    }
    return result;
}

void DialogueWindow::request(std::string kind, std::string query, std::string original)
{
    static unsigned long long serial = 0;
    resetProposal();
    mPending.clear();
    if (kind != "preview")
        mPreviews.clear();
    mKind = kind;
    mQuery = query;
    mOptions = options();
    mSentAt = Clock::now();
    const auto id = std::to_string(std::chrono::system_clock::now().time_since_epoch().count())
        + "-" + std::to_string(++serial);
    std::string context;
    for (auto it = mHistoryContents.rbegin(); it != mHistoryContents.rend(); ++it)
    {
        if (context.size() + (*it)->mText.size() + 1 > 16384)
            break;
        context.insert(0, (*it)->mText + "\n");
    }
    std::ofstream out("Harness/request.tmp", std::ios::binary | std::ios::trunc);
    out << id << '\n' << kind << '\n' << hexText(mPtr.getClass().getName(mPtr)) << '\n'
        << hexText(query) << '\n' << hexText(original) << '\n' << hexText(context) << '\n';
    for (const auto& option : mOptions)
        out << std::get<0>(option) << ' ' << hexText(std::get<1>(option)) << '\n';
    if (mPtr.getClass().isNpc())
    {
        if (kind == "preview" || kind == "click")
        {
            for (const auto& dest : mPtr.get<ESM::NPC>()->mBase->getTransport())
            {
                if (!dest.mCellName.empty())
                    continue;
                const auto grid = ESM::positionToExteriorCellLocation(dest.mPos.pos[0], dest.mPos.pos[1]);
                if (grid.mX == -3 && grid.mY == -3)
                {
                    out << "destination.v1 " << hexText("Balmora") << '\n';
                    break;
                }
            }
        }
        const auto player = MWMechanics::getPlayer();
        const auto& stats = player.getClass().getNpcStats(player);
        const auto& other = mPtr.getClass().getNpcStats(mPtr);
        const auto faction = mPtr.getClass().getPrimaryFaction(mPtr);
        out << "social.v1 " << hexText(mPtr.getCellRef().getRefId().serializeText()) << ' '
            << static_cast<int>(stats.getSkill(ESM::Skill::Speechcraft).getModified()) << ' '
            << static_cast<int>(stats.getAttribute(ESM::Attribute::Personality).getModified()) << ' '
            << static_cast<int>(stats.getAttribute(ESM::Attribute::Intelligence).getModified()) << ' '
            << stats.getReputation() << ' '
            << MWBase::Environment::get().getMechanicsManager()->getDerivedDisposition(mPtr) << ' '
            << static_cast<int>(other.getSkill(ESM::Skill::Speechcraft).getModified()) << ' '
            << (faction.empty() ? "-" : hexText(faction.toString())) << '\n';
        const auto ref = mPtr.getCellRef().getRefNum();
        if (ref.isSet())
            out << "instance.v1 " << hexText(ref.toString()) << '\n';
        auto& store = player.getClass().getInventoryStore(player);
        for (int slot = 0; slot < MWWorld::InventoryStore::Slots; ++slot)
        {
            if (slot > 11 && ((slot != 16 && slot != 17) || stats.getDrawState() != MWMechanics::DrawState::Weapon))
                continue;
            const auto it = store.getSlot(slot);
            if (it == store.end())
                continue;
            const MWWorld::Ptr item = *it;
            const auto& type = item.getClass();
            if (!type.showsInInventory(item))
                continue;
            int power = 0;
            if (item.getType() == ESM::Armor::sRecordId)
                power = item.get<ESM::Armor>()->mBase->mData.mArmor;
            else if (item.getType() == ESM::Weapon::sRecordId)
            {
                const auto& data = item.get<ESM::Weapon>()->mBase->mData;
                power = std::max({data.mChop[1], data.mSlash[1], data.mThrust[1]});
            }
            int condition = 100;
            if (type.hasItemHealth(item) && type.getItemMaxHealth(item) > 0)
                condition = static_cast<int>(std::clamp(100.0 * type.getItemHealth(item) / type.getItemMaxHealth(item), 0.0, 100.0));
            out << "equipped.v1 " << slot << ' ' << std::max(0, type.getValue(item)) << ' '
                << std::max(0, power) << ' ' << condition << ' '
                << hexText(item.getCellRef().getRefId().toString()) << '\n';
        }
    }
    if (kind == "ask" && mTopicsList->getEnabled())
    {
        const auto scene = HarnessWorld::snapshot(id, mPtr);
        if (!scene.empty())
        {
            out << "scene.v1 " << hexText(scene) << '\n';
            out << "class.v1 " << hexText(mPtr.get<ESM::NPC>()->mBase->mClass.serializeText()) << '\n';
            out << "willing.v1 " << HarnessWorld::willingness(mPtr) << '\n';
        }
    }
    out.close();
    std::error_code ec;
    if (out)
        std::filesystem::rename("Harness/request.tmp", "Harness/request.txt", ec);
    if (out && !ec)
    {
        mPending = id;
        mHint->setOnlyText("...");
    }
    else
        finishChat(-1, {});
}

void DialogueWindow::afterTopic(const std::string& topic, size_t previous)
{
    if (!mChat || mPtr.isEmpty() || topic.empty())
        return;
    mPending.clear();
    if (mRewrite)
    {
        for (size_t i = mHistoryContents.size(); i > previous; --i)
            if (dynamic_cast<Response*>(mHistoryContents[i - 1].get()))
            {
                mResponseIndex = i - 1;
                request("rewrite", topic, mHistoryContents[i - 1]->mText);
                return;
            }
    }

}

void DialogueWindow::dispatch(Option option)
{
    const auto& [kind, label, id] = option;
    mDispatch = true;
    if (kind == "choice")
        onChoiceActivated(id);
    else
        onSelectListItem(label);
    mDispatch = false;
}

void DialogueWindow::finishChat(int index, const std::string& text)
{
    const std::string requestId = std::move(mPending);
    mPending.clear();
    mHint->setOnlyText("");
    if (mKind == "look")
    {
        if (!text.empty())
            addMessageBox(text);
        return;
    }
    if (mKind == "rewrite")
    {
        if (!text.empty() && mResponseIndex < mHistoryContents.size())
        {
            auto& base = mHistoryContents[mResponseIndex]->mText;
            mVariants.emplace_back(mResponseIndex, base, text);
            if (mRewrite)
            {
                base = text;
                updateHistory();
            }
        }
        return;
    }
    if (mKind == "preview")
    {
        if (mHover == mQuery)
        {
            mPreviews[mQuery] = text;
            mHint->setOnlyText(text);
        }
        return;
    }
    if (mOptions != options())
        return;
    if (mKind == "click")
        insertDraft(text);
    else if (mKind == "ask")
    {
        const bool selected = index >= 0 && static_cast<size_t>(index) < mOptions.size();
        if (!selected || (std::get<0>(mOptions[index]) != "topic" && std::get<0>(mOptions[index]) != "choice"))
        {
            addMessageBox(text.empty() ? mLabels[4] : text);
            // Only a displayed line earns a receipt. Keep the text out of the log.
            if (!selected && !requestId.empty() && !text.empty())
            {
                Log(Debug::Info) << "[HARNESS_DIALOGUE_ACK] " << requestId;
                publishDialogueMarker("Harness/displayed.txt", requestId);
            }
        }
        if (selected)
            dispatch(mOptions[index]);
    }
}

void DialogueWindow::pollChat()
{
    const auto now = Clock::now();
    if (now < mNextPoll)
        return;
    mNextPoll = now + std::chrono::milliseconds(45);
    mChat->setEnabled(!mGoodbye);
    std::string hover;
    auto* focus = MyGUI::InputManager::getInstance().getMouseFocusWidget();
    if (focus && mTopicsList->getEnabled())
    {
        const auto prefix = mTopicsList->getName() + "_item_";
        if (focus->getName().find(prefix) == 0)
        {
            const auto label = focus->getName().substr(prefix.size());
            for (size_t i = 0; i < mTopicsList->getItemCount(); ++i)
                if (mTopicsList->getItemNameAt(i) == label && mTopicsList->getItemWidget(label) == focus)
                    hover = label;
        }
    }
#ifdef HARNESS_TRAVEL_TEST
    static int stage = 0;
    if (mPtr.getCellRef().getRefId() == ESM::RefId::stringRefId("arrille")
        && std::filesystem::is_regular_file("Harness/branch-test.txt"))
    {
        static auto opened = now;
        hover.clear();
        if (stage == 0 && mPending.empty() && now - opened > std::chrono::milliseconds(500))
        {
            std::string question;
            std::ifstream input("Harness/branch-test.txt");
            if (std::getline(input, question) && !question.empty())
            {
                mChat->setOnlyText(question);
                submit(mChat);
                stage = 1;
                return;
            }
        }
        if (stage == 1 && mPending.empty())
        {
            stage = 2;
            opened = now;
        }
        if (stage == 2 && now - opened > std::chrono::seconds(1))
        {
            stage = 3;
            return onByeClicked(nullptr);
        }
    }
    if (mPtr.getCellRef().getRefId() == ESM::RefId::stringRefId("fargoth"))
    {
        static std::ifstream lines("Harness/escort-test.txt");
        static const auto opened = now;
        hover.clear();
        if (stage < 3 && mPending.empty() && now - opened > std::chrono::milliseconds(500))
        {
            std::string question;
            if (std::getline(lines, question) && !question.empty())
            {
                mChat->setOnlyText(question);
                submit(mChat);
                if (!mPending.empty())
                {
                    ++stage;
                    Log(Debug::Info) << "[ESCORT_INPUT] sent=" << stage;
                }
                return;
            }
        }
    }
    if (mPtr.getCellRef().getRefId() == ESM::RefId::stringRefId("meldor"))
    {
        static std::string mode;
        if (!stage)
            std::ifstream("Harness/world-mode.txt") >> mode;
        if (mode == "take" || mode == "throw" || mode == "strike")
        {
            hover.clear();
            static const auto opened = now;
            if (stage == 0 && mPending.empty() && now - opened > std::chrono::milliseconds(500))
            {
                ++stage;
                mChat->setOnlyText(mLabels[12]);
                submit(mChat);
                Log(Debug::Info) << "[WORLD_INPUT] insult=sent";
                return;
            }
            if (stage == 1 && mPending.empty())
            {
                ++stage;
                mChat->setOnlyText(mLabels[mode == "take" ? 13 : mode == "throw" ? 14 : 15]);
                submit(mChat);
                Log(Debug::Info) << "[WORLD_INPUT] action=sent";
                return;
            }
            if (stage == 2 && !mProposal.empty())
            {
                ++stage;
                approve(nullptr);
                if (!mAccepted.empty())
                    Log(Debug::Info) << "[WORLD_INPUT] confirmed=yes";
                return;
            }
        }
    }
    if (mPtr.getCellRef().getRefId() == ESM::RefId::stringRefId("darvame hleran"))
    {
        hover.clear();
        static std::string service;
        static size_t history = 0;
        if (stage < 2)
        {
            for (const auto& option : options())
                if (std::get<0>(option) == "travel" && mTopicsList->getItemWidget(std::get<1>(option)))
                    service = std::get<1>(option);
            hover = service;
        }
        if (stage == 0 && mKind == "preview" && !mPending.empty())
            ++stage;
        else if (stage == 1 && mPending.empty())
        {
            ++stage;
            history = mHistoryContents.size();
            onSelectListItem(service);
            return;
        }
        else if (stage == 2 && mPending.empty())
        {
            if (mHistoryContents.size() != history || mChat->getOnlyText().empty())
                return;
            Log(Debug::Info) << "[DRAFT_INPUT] preview_inserted";
            ++stage;
            onSelectListItem(service);
            mChat->setOnlyText(mLabels[8]);
            edited(mChat);
            return;
        }
        else if (stage == 3 && mPending.empty())
        {
            if (mHistoryContents.size() != history || mChat->getOnlyText().asUTF8() != mLabels[8])
                return;
            Log(Debug::Info) << "[DRAFT_INPUT] edit_preserved";
            ++stage;
            submit(mChat);
            return;
        }
        else if (stage == 4 && mPending.empty())
        {
            ++stage;
            Log(Debug::Info) << "[DRAFT_INPUT] changed_intent";
            history = mHistoryContents.size();
            onSelectListItem(service);
            return;
        }
        else if (stage == 5 && mPending.empty())
        {
            if (mHistoryContents.size() != history || mChat->getOnlyText().empty())
                return;
            ++stage;
            Log(Debug::Info) << "[DRAFT_INPUT] click_inserted";
            mChat->setOnlyText(mLabels[5]);
            submit(mChat);
            if (!mPending.empty())
                Log(Debug::Info) << "[HARNESS_TRAVEL] question=sent";
            return;
        }
        else if (stage == 6 && mPending.empty() && std::filesystem::is_regular_file("Harness/returned.txt"))
        {
            static const auto returnedAt = now;
            if (now - returnedAt < std::chrono::milliseconds(900))
                return;
            ++stage;
            std::string reason;
            std::ifstream receipt("Harness/returned.txt");
            if (!std::getline(receipt, reason) || reason != "cancelled")
                return;
            mChat->setOnlyText(mLabels[5]);
            submit(mChat);
            if (!mPending.empty())
                Log(Debug::Info) << "[HARNESS_TRAVEL] retry=sent";
            return;
        }
    }
#endif
    if (hover != mHover)
    {
        mHover = hover;
        mHoveredAt = now;
        if (mKind == "preview")
        {
            mPending.clear();
            mHint->setOnlyText("");
        }
    }
    if (mPending.empty())
    {
        if (!hover.empty() && now - mHoveredAt >= std::chrono::milliseconds(550))
        {
            mHoveredAt = now + std::chrono::hours(24);
            const auto cached = mPreviews.find(hover);
            if (cached != mPreviews.end())
                mHint->setOnlyText(cached->second);
            else
                request("preview", hover);
        }
        return;
    }
    if (!mProposal.empty() || !mAccepted.empty())
    {
        if (now - mSentAt > std::chrono::seconds(13))
            return reject(nullptr);
        if (!mProposal.empty())
            return;
    }
    else if (now - mSentAt > (mKind == "click" ? std::chrono::seconds(3) : std::chrono::seconds(6)))
    {
        finishChat(-1, {});
        return;
    }
    std::error_code ec;
    if (std::filesystem::file_size("Harness/response.txt", ec) > 4300 || ec)
        return;
    std::ifstream in("Harness/response.txt", std::ios::binary);
    std::string id, encoded;
    int index = -1;
    if (std::getline(in, id) && id == mPending && (in >> index) && in.get() == '\n' && std::getline(in, encoded))
    {
        const std::string text = plainText(encoded);
        std::string control;
        std::getline(in, control);
        in.close();
#ifdef HARNESS_TRAVEL_TEST
        if (mKind == "ask" && mPtr.getCellRef().getRefId() == ESM::RefId::stringRefId("fargoth")
            && (text.empty() || index != -1 || (stage < 3 && !control.empty())))
            Log(Debug::Info) << "[ESCORT_INPUT] error=unexpected_response";
#endif
        if (control.empty() && mAccepted.empty())
            return finishChat(index, text);
        if (mKind != "ask" || index != -1 || mOptions != options() || !mTopicsList->getEnabled())
            return reject(nullptr);
        if (control.rfind("companion.v1 ", 0) == 0 && mAccepted.empty() && mPtr.getClass().isNpc())
        {
            const bool agreed = HarnessWorld::accompany(id, control.substr(13), mPtr);
#ifdef HARNESS_TRAVEL_TEST
            if (agreed)
                Log(Debug::Info) << "[ESCORT_INPUT] accepted=" << control.substr(13);
#endif
            finishChat(-1, agreed ? text : mLabels[10]);
            if (agreed)
                onByeClicked(nullptr);
            return;
        }
        if ((control == "insult.v1" || control == "admire.v1") && mPtr.getClass().isNpc() && mAccepted.empty())
        {
            const int before = mPtr.getClass().getNpcStats(mPtr).getBaseDisposition();
            const int change = control == "admire.v1" ? 100 - std::clamp(before, 95, 100) : -std::clamp(before, 0, 5);
            MWBase::Environment::get().getDialogueManager()->applyBarterDispositionChange(change);
#ifdef HARNESS_TRAVEL_TEST
            Log(Debug::Info) << "[WORLD_INPUT] disposition=" << before << "," << mPtr.getClass().getNpcStats(mPtr).getBaseDisposition();
#endif
            return finishChat(-1, text);
        }
        std::istringstream input(control);
        std::string tag, ticket, verb, uid, extra;
        if (!(input >> tag >> ticket >> verb >> uid) || ticket != id || (input >> extra))
            return reject(nullptr);
        if (tag == "proposal.v1")
        {
            if (mAccepted.empty() && !text.empty())
            {
                mProposal = "action.v1 " + ticket + " " + verb + " " + uid;
                addMessageBox(text);
                mHint->setOnlyText("");
                mApprove->setVisible(true);
                mReject->setVisible(true);
            }
            return;
        }
        if (mAccepted.empty() || control != mAccepted)
            return reject(nullptr);
        resetProposal();
        mPending.clear();
        mFeedbackId = ticket;
        mFeedbackStart = now;
        if (HarnessWorld::execute(ticket, verb, uid, mPtr))
            onByeClicked(nullptr);
        else
            mHint->setOnlyText(mLabels[10]);
    }
}

    // A spoken request stages a single item in the real, initially empty basket.
    void TradeWindow::prepareSpokenItem(
        const MWWorld::Ptr& merchant, const std::string& ticket, const std::string& product)
    {
        const auto deny = [&ticket](const char* reason) {
            Log(Debug::Info) << "[HARNESS_BARTER] ticket=" << ticket << " denied=" << reason;
        };
        const auto windows = MWBase::Environment::get().getWindowManager();
        auto* basket = windows->getInventoryWindow()->getTradeModel();
        if (!isVisible() || mPtr != merchant || !mTradeModel || !basket || mCurrentBalance || mCurrentMerchantOffer
            || !basket->getItemsBorrowedToUs().empty() || !mTradeModel->getItemsBorrowedToUs().empty())
            return deny("basket_busy");
        int selected = -1;
        for (size_t i = 0; i < mTradeModel->getItemCount(); ++i)
        {
            const auto stack = mTradeModel->getItem(static_cast<int>(i));
            const auto& item = stack.mBase;
            if (item.isEmpty() || !Misc::StringUtils::ciEqual(item.getCellRef().getRefId().serializeText(), product))
                continue;
            const auto& cls = item.getClass();
            const auto& ref = item.getCellRef();
            if (selected >= 0)
                return deny("ambiguous_stack");
            if (stack.mCount == 0 || stack.mType != ItemStack::Type_Normal || stack.mFlags != 0
                || !ref.getSoul().empty()
                || (cls.hasItemHealth(item) && cls.getItemHealth(item) != cls.getItemMaxHealth(item)))
                return deny("item_condition");
            if (!cls.getScript(item).empty() || item.getRefData().getLuaScripts())
                return deny("scripted");
            if (!MWBase::Environment::get().getMechanicsManager()->getStolenItemOwners(ref.getRefId()).empty())
                return deny("stolen");
            selected = static_cast<int>(i);
        }
        if (selected < 0)
            return deny("not_for_sale");
        const auto id = mTradeModel->getItem(selected).mBase.getCellRef().getRefId();
        mItemToSell = selected;
        sellItem(nullptr, 1);
        const auto bought = basket->getItemsBorrowedToUs();
        if (bought.size() != 1 || bought.front().mCount != 1 || bought.front().mBase.getCellRef().getRefId() != id
            || !mTradeModel->getItemsBorrowedToUs().empty() || mCurrentBalance >= 0
            || mCurrentBalance != mCurrentMerchantOffer)
            return deny("offer_mismatch");
        const int price = -mCurrentBalance;
        Log(Debug::Info) << "[HARNESS_BARTER] ticket=" << ticket << " price=" << price;
#ifdef HARNESS_TRAVEL_TEST
        if (!std::filesystem::is_regular_file("Harness/test-purchase.flag"))
            return;
        const auto player = MWMechanics::getPlayer();
        auto& bag = player.getClass().getContainerStore(player);
        const int before = bag.count(id);
        const int gold = bag.count(MWWorld::ContainerStore::sGoldId);
        const int pool = getMerchantGold();
        onOfferButtonClicked(nullptr);
        if (windows->getMode() != GM_Barter && bag.count(id) == before + 1
            && bag.count(MWWorld::ContainerStore::sGoldId) == gold - price
            && merchant.getClass().getCreatureStats(merchant).getGoldPool() == pool + price)
            Log(Debug::Info) << "[HARNESS_BARTER] ticket=" << ticket << " purchased=1";
        else
            deny(windows->getMode() == GM_Barter ? "offer_refused" : "receipt_mismatch");
#endif
    }
