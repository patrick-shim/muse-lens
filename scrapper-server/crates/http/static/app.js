"use strict";
// Refresh read-only activity only while the visible page has no edits or open details.
let dirty=false;
document.addEventListener("input",event=>{if(event.target.closest("form"))dirty=true;});
document.addEventListener("change",event=>{if(event.target.closest("form"))dirty=true;});
const delay=Number(document.body.dataset.refresh);
if(Number.isFinite(delay)&&delay>=5){window.setInterval(()=>{if(document.visibilityState==="visible"&&!dirty&&!document.querySelector("details[open]")&&!document.activeElement?.closest("form")){window.location.reload();}},delay*1000);}
// Enhance bulk selection only; individual Delete forms work without JavaScript.
const profileSelection=document.getElementById("profile-delete-selection");
if(profileSelection){
  const choices=Array.from(document.querySelectorAll('input[form="profile-delete-selection"][data-profile-id][data-row-version]'));
  const all=document.getElementById("select-all-profiles"),count=document.getElementById("profile-delete-count");
  const selection=profileSelection.elements.namedItem("selection_json"),submit=profileSelection.querySelector("button");
  const canonical=value=>typeof value==="string"&&/^[1-9][0-9]{0,18}$/.test(value);
  const update=()=>{
    const selected=choices.filter(choice=>choice.checked);
    const valid=selected.length>0&&selected.length<=1000&&selected.every(choice=>canonical(choice.dataset.profileId)&&canonical(choice.dataset.rowVersion));
    // Keep int64 identities as decimal text; Number would round large IDs.
    selection.value=valid?'['+selected.map(choice=>'{"id":'+choice.dataset.profileId+',"row_version":'+choice.dataset.rowVersion+'}').join(',')+']':'[]';
    submit.disabled=!valid;
    count.textContent=selected.length>1000?'Select at most 1,000 profiles':selected.length+' selected';
    all.checked=choices.length>0&&selected.length===choices.length;
    all.indeterminate=selected.length>0&&selected.length<choices.length;
  };
  for(const choice of choices){choice.disabled=false;choice.closest("label").hidden=false;choice.addEventListener("change",update);}
  all.addEventListener("change",()=>{for(const choice of choices)choice.checked=all.checked;update();});
  profileSelection.addEventListener("submit",event=>{update();if(submit.disabled)event.preventDefault();});
  profileSelection.hidden=choices.length===0;
  update();
}
