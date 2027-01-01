-- Isolated PLAYER snapshot, no equipment or world mutations.
package.path='openmw/project-harness/?.lua;'..package.path
local cell,eq,stance,observer={}, {},0,{}
local function valid() return true end
local player,npc={isValid=valid,cell=cell},{isValid=valid,cell=cell}
local effects={invisibility=0,chameleon=0}
local werewolf=false
local function record(item) return item.record end
local types={
    NPC={objectIsInstance=function(x) return x==npc end,
        record=function(x) assert(x==npc); return observer end,
        isWerewolf=function(x) assert(x==player); return werewolf end},
    Player={objectIsInstance=function(x) return x==player end},
    Actor={
        EQUIPMENT_SLOT={Helmet=0,Cuirass=1,Greaves=2,LeftPauldron=3,RightPauldron=4,
            LeftGauntlet=5,RightGauntlet=6,Boots=7,Shirt=8,Pants=9,Skirt=10,Robe=11,
            LeftRing=12,RightRing=13,Amulet=14,Belt=15,CarriedRight=16,CarriedLeft=17,Ammunition=18},
        STANCE={Nothing=0,Weapon=1,Spell=2},
        getStance=function() return stance end,
        isDead=function() return false end,
        activeEffects=function() return {getEffect=function(_,k) return {magnitude=effects[k]} end} end,
        getEquipment=function(x) assert(x==player); return eq end,
        inventory=function() error('inventory is private') end,
    },
    Armor={record=record},Clothing={record=record},
    Weapon={record=record,TYPE={ShortBladeOneHand=0,LongBladeOneHand=1,LongBladeTwoHand=2,
        BluntOneHand=3,AxeOneHand=7,MarksmanThrown=11}},
    Item={itemData=function(x) return {condition=x.current} end},
}
package.loaded['openmw.types']=types
local outfit=require('scripts.project_harness.outfit')
local function expect(expected)
    local result=outfit.snapshot(player,npc)
    assert(result==expected,tostring(result)..' ~= '..tostring(expected))
    if result then assert(#result<=1250 and not result:find('[^0-9a-f ;%-]')) end
end
local function clothing(id)
    return {type=types.Clothing,recordId=id,isValid=valid,record={value=20}}
end
local function armor(id)
    return {type=types.Armor,recordId=id,isValid=valid,current=18,
        record={value=400,baseArmor=30,health=40}}
end
local hidden=setmetatable({},{__index=function() error('read a hidden item') end})
expect('-')
observer.primaryFaction='Hlaalu'
eq={[12]=hidden,[13]=hidden,[14]=hidden,[15]=hidden,[18]=hidden}
expect('486c61616c75')
eq[16],eq[17]=hidden,hidden
expect('486c61616c75')
stance=2
expect('486c61616c75')
observer.primaryFaction=nil
eq={[8]=clothing('top'),[9]=clothing('leg')}
expect('-;8 20 0 100 746f70;9 20 0 100 6c6567')
eq={[1]=armor('A'),[2]=armor('B'),[8]=hidden,[9]=hidden}
expect('-;1 400 30 45 41;2 400 30 45 42')
eq[2],eq[10]=hidden,clothing('C')
expect('-;1 400 30 45 41;10 20 0 100 43')
eq={[0]=armor('H'),[5]=armor('G'),[7]=armor('B'),[11]=clothing('R')}
for _,i in ipairs({1,2,3,4,8,9,10}) do eq[i]=hidden end
expect('-;0 400 30 45 48;5 400 30 45 47;7 400 30 45 42;11 20 0 100 52')
stance=1
local blade={type=types.Weapon,isValid=valid,recordId='W',current=5,
    record={type=1,health=15,value=99,chopMaxDamage=2,slashMaxDamage=23,thrustMaxDamage=6}}
eq={[16]=blade,[17]=armor('S')}
expect('-;16 99 23 33 57;17 400 30 45 53')
eq[17],blade.record.type=hidden,2
expect('-;16 99 23 33 57')
eq[17],blade.record.type,blade.current=nil,11,nil
expect('-;16 99 23 100 57')
eq={[8]=clothing('я|;')}
expect('-;8 20 0 100 d18f7c3b')
effects.invisibility=1
expect(nil)
effects.invisibility,effects.chameleon=0,100
expect(nil)
effects.chameleon,werewolf=0,true
expect(nil)
werewolf=false
npc.cell={}
expect(nil)
npc.cell=cell
eq=nil
expect(nil)
eq={broken=true}
expect(nil)
eq={[8]=clothing('A')}
types.Actor.EQUIPMENT_SLOT.Shirt=nil
expect(nil)
types.Actor.EQUIPMENT_SLOT.Shirt=8
eq[8].record.value=0/0
expect(nil)
eq={[8]=clothing('')}
expect(nil)
eq={[1]=armor('A')}
eq[1].current=nil
expect(nil)
eq[1]=hidden
expect(nil)
eq={[8]=clothing(string.rep('x',512)),[9]=clothing(string.rep('y',512))}
expect(nil)
eq={}
observer=nil
expect(nil)
print('Visible outfit snapshot passed')
