// Project Harness, 2026-12-31. GPL-3.0-only. Included inside namespace MWGui.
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
    mChat->eventEditSelectAccept += MyGUI::newDelegate(this, &DialogueWindow::submit);
    auto* button = parent->createWidget<MyGUI::Button>("MW_Button", MyGUI::IntCoord(211, 355, 93, 26), right);
    button->setCaption(mLabels[1]);
    button->eventMouseButtonClick += MyGUI::newDelegate(this, &DialogueWindow::send);
    mStyle = parent->createWidget<MyGUI::Button>("MW_Button", MyGUI::IntCoord(309, 355, 71, 26), right);
    mStyle->eventMouseButtonClick += MyGUI::newDelegate(this, &DialogueWindow::toggleStyle);
    mRewrite = mode == "rewrite";
    mStyle->setCaption(mRewrite ? mLabels[2] : mLabels[3]);
}

void DialogueWindow::toggleStyle(MyGUI::Widget*)
{
    mRewrite = !mRewrite;
    mStyle->setCaption(mRewrite ? mLabels[2] : mLabels[3]);
    for (const auto& [index, original, variant] : mVariants)
        mHistoryContents.at(index)->mText = mRewrite ? variant : original;
    updateHistory();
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
    const auto* manager = MWBase::Environment::get().getDialogueManager();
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
    if (!mDispatch)
        request("click", topic);
}

void DialogueWindow::dispatch(Option option)
{
    const auto& [kind, label, id] = option;
    mDispatch = true;
    if (kind == "choice")
        onChoiceActivated(id);
    else
        onSelectListItem(label, id);
    mDispatch = false;
}

void DialogueWindow::finishChat(int index, const std::string& text)
{
    mPending.clear();
    mHint->setOnlyText("");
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
    {
        mHint->setOnlyText(text);
        for (const auto& option : mOptions)
            if (std::get<1>(option) == mQuery && std::get<0>(option) != "choice" && std::get<0>(option) != "topic")
            {
                if (!text.empty())
                    addMessageBox(text);
                dispatch(option);
                return;
            }
    }
    else if (mKind == "ask")
    {
        const bool selected = index >= 0 && static_cast<size_t>(index) < mOptions.size();
        if (!selected || (std::get<0>(mOptions[index]) != "topic" && std::get<0>(mOptions[index]) != "choice"))
            addMessageBox(text.empty() ? mLabels[4] : text);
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
    if (mPtr.getCellRef().getRefId() == ESM::RefId::stringRefId("darvame hleran"))
    {
        hover = stage < 2 ? "Travel" : "";
        if (stage == 0 && mKind == "preview" && !mPending.empty())
            ++stage;
        else if (stage == 1 && mPending.empty())
        {
            ++stage;
            for (const auto& [kind, label, id] : options())
                if (kind == "topic" && (label == "background" || label == "Seyda Neen"))
                {
                    toggleStyle(nullptr);
                    onSelectListItem(label, id);
                    return;
                }
        }
        else if (stage == 2 && mPending.empty())
        {
            ++stage;
            if (!mRewrite)
                toggleStyle(nullptr);
            for (const auto& [kind, label, id] : options())
                if (kind == "topic" && (label == "background" || label == "Seyda Neen"))
                {
                    onSelectListItem(label, id);
                    return;
                }
        }
        else if (stage == 3 && mPending.empty())
        {
            ++stage;
            mChat->setOnlyText(mLabels[5]);
            submit(mChat);
            if (!mPending.empty())
                Log(Debug::Info) << "[HARNESS_TRAVEL] question=sent";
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
    if (now - mSentAt > (mKind == "click" ? std::chrono::seconds(3) : std::chrono::seconds(6)))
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
        finishChat(index, plainText(encoded));
}
